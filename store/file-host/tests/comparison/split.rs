//! The strict reply window and the worker calls made inside it.
use super::{
    values::EditKind,
    workload::{self, count_io, Reading},
    FileIo,
};
use exact_store_api::{Refusal, Store};
use exact_store_file_host::{Handle, NativeDirectory};
use exact_store_web::native::{runs::Counts, FRAME, RUN_HEADER, UNIT};
use std::{
    collections::BTreeMap,
    fmt,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Kind {
    Flush,
    Merge,
    PartCleaning,
    ValueRelocation,
    Floor,
    Spare,
    TailCount,
    Checkpoint,
    Other,
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Flush => "flush",
            Self::Merge => "merge",
            Self::PartCleaning => "part-cleaning",
            Self::ValueRelocation => "value-relocation",
            Self::Floor => "floor",
            Self::Spare => "spare",
            Self::TailCount => "tail-count",
            Self::Checkpoint => "checkpoint",
            Self::Other => "other",
        })
    }
}

pub(super) enum Activity {
    Native {
        layout: Counts,
        run_lengths: u64,
        run_headers: bool,
    },
    Sqlite(usize),
    Other,
}

pub(super) fn native_activity(store: &Handle) -> Activity {
    const RUN_FILES: usize = 5;
    let run = NativeDirectory::take_work().by[RUN_FILES];
    Activity::Native {
        layout: store.layout_counts(),
        run_lengths: run.lengths,
        run_headers: run.reads > 0 && run.read_bytes == run.reads * RUN_HEADER as u64,
    }
}

impl Activity {
    fn kind(before: Self, after: Self, io: FileIo) -> Kind {
        match (before, after) {
            (Self::Sqlite(before), Self::Sqlite(after)) if after > before => Kind::Checkpoint,
            (
                Self::Native { layout: before, .. },
                Self::Native {
                    layout: after,
                    run_lengths,
                    run_headers,
                },
            ) => {
                // Layout publications take precedence over a floor or tail work
                // in the same call. A running merge may publish without starting a job.
                if after.values[6] > before.values[6] {
                    Kind::ValueRelocation
                } else if after.cleanings > before.cleanings {
                    Kind::PartCleaning
                } else if after.jobs[0] > before.jobs[0] {
                    Kind::Flush
                } else if after.slices > before.slices {
                    Kind::Merge
                } else if after.created > before.created {
                    Kind::Spare
                } else if io.write_calls == 1
                    && io.write_bytes == (UNIT + FRAME) as u64
                    && io.sync_calls == 1
                {
                    Kind::Floor
                } else if io.write_calls == 0
                    && (run_lengths > 0 || run_headers)
                    && after.reads == before.reads
                    && after.values[4] == before.values[4]
                {
                    Kind::TailCount
                } else {
                    Kind::Other
                }
            }
            _ => Kind::Other,
        }
    }
}

pub(super) struct Call {
    kind: Kind,
    time: Duration,
    pub io: FileIo,
}

impl Call {
    pub fn nanos(&self) -> u64 {
        ns(self.time)
    }

    pub fn measure<S: Store>(
        store: &mut S,
        meter: &dyn Fn(&S) -> FileIo,
        observe: &dyn Fn(&S) -> Activity,
    ) -> (Result<bool, Refusal>, Instant, Instant, Self) {
        let before = observe(store);
        let start = Instant::now();
        let result = store.maintain();
        let end = Instant::now();
        let io = meter(store);
        let kind = Activity::kind(before, observe(store), io);
        let time = end.duration_since(start);
        (result, start, end, Self { kind, time, io })
    }
}

impl fmt::Display for Call {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            r#"{{"kind":"{}","ns":{},"io":{}}}"#,
            self.kind,
            self.time.as_nanos(),
            Traffic(self.io),
        )
    }
}

struct Traffic(FileIo);

impl Traffic {
    fn counts(&self) -> [u64; 3] {
        [
            self.0.write_bytes,
            self.0.sync_calls,
            self.0.directory_syncs,
        ]
    }
}

impl fmt::Display for Traffic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [bytes, barriers, directories] = self.counts();
        write!(
            f,
            r#"{{"write_bytes":{bytes},"barriers":{barriers},"directory_syncs":{directories}}}"#
        )
    }
}

pub(super) struct Timeline {
    start: Instant,
    last: Instant,
    offer: Duration,
    offer_io: FileIo,
    total: FileIo,
    calls: Vec<Call>,
}

impl Timeline {
    pub fn new() -> Self {
        let start = Instant::now();
        Self {
            start,
            last: start,
            offer: Duration::ZERO,
            offer_io: FileIo::default(),
            total: FileIo::default(),
            calls: Vec::new(),
        }
    }

    fn account_offer(&mut self, until: Instant, io: FileIo) {
        self.offer += until.duration_since(self.last);
        count_io(&mut self.offer_io, io);
        count_io(&mut self.total, io);
    }

    pub fn maintain<S: Store>(
        &mut self,
        store: &mut S,
        meter: &dyn Fn(&S) -> FileIo,
        observe: &dyn Fn(&S) -> Activity,
    ) -> Result<bool, Refusal> {
        let offer_io = meter(store);
        let (result, start, end, call) = Call::measure(store, meter, observe);
        self.account_offer(start, offer_io);
        self.last = end;
        count_io(&mut self.total, call.io);
        self.calls.push(call);
        result
    }

    pub fn finish(mut self, end: Instant, offer_io: FileIo, retries: u64) -> BatchWork {
        self.account_offer(end, offer_io);
        BatchWork {
            reply: end.duration_since(self.start),
            offer: self.offer,
            offer_io: self.offer_io,
            total: self.total,
            calls: self.calls,
            retries,
        }
    }
}

pub(super) struct BatchWork {
    pub reply: Duration,
    offer: Duration,
    offer_io: FileIo,
    total: FileIo,
    calls: Vec<Call>,
    retries: u64,
}

impl BatchWork {
    fn service_time(&self) -> Duration {
        self.calls.iter().map(|call| call.time).sum()
    }

    fn split(&self, index: usize) -> impl fmt::Display + '_ {
        let longest = self.calls.iter().max_by_key(|call| call.time);
        BatchFields {
            batch: self,
            index,
            longest,
        }
    }
}

struct BatchFields<'a> {
    batch: &'a BatchWork,
    index: usize,
    longest: Option<&'a Call>,
}

impl fmt::Display for BatchFields<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let batch = self.batch;
        write!(
            f,
            r#""batch":{},"reply_ns":{},"offer_ns":{},"service_ns":{},"service_calls":{},"busy_retries":{},"io":{},"offer_io":{},"largest_call":"#,
            self.index,
            batch.reply.as_nanos(),
            batch.offer.as_nanos(),
            batch.service_time().as_nanos(),
            batch.calls.len(),
            batch.retries,
            Traffic(batch.total),
            Traffic(batch.offer_io),
        )?;
        match self.longest {
            Some(call) => call.fmt(f),
            None => f.write_str("null"),
        }
    }
}

#[derive(Default)]
struct Work<'a> {
    time: Duration,
    io: FileIo,
    count: usize,
    longest: Option<&'a Call>,
}

impl<'a> Work<'a> {
    fn add(&mut self, call: &'a Call) {
        self.time += call.time;
        count_io(&mut self.io, call.io);
        self.count += 1;
        if self.longest.is_none_or(|longest| call.time > longest.time) {
            self.longest = Some(call);
        }
    }
}

pub(super) const STRICT_WIDTH: u32 = 100;
pub(super) const STRICT_BATCHES: u32 = 100;

#[derive(Default)]
pub(super) struct Batches(pub Vec<BatchWork>);

impl Batches {
    pub fn check(&self, backend: &str) {
        assert_eq!(self.0.len(), STRICT_BATCHES as usize);
        for batch in &self.0 {
            check_clock(batch.reply, batch.offer, batch.service_time()).unwrap();
            match backend {
                "native" => assert_eq!(batch.calls.len() as u64, batch.total.maintenance_slices),
                "sqlite" => assert_eq!(batch.calls.len() as u64, batch.retries),
                _ => {}
            }
        }
        let (offer, total) = self.io();
        let mut accounted = offer;
        for work in self.by_kind().values() {
            count_io(&mut accounted, work.io);
        }
        assert_eq!(Traffic(accounted).counts(), Traffic(total).counts());
    }

    pub fn io(&self) -> (FileIo, FileIo) {
        let (mut offer, mut total) = (FileIo::default(), FileIo::default());
        for batch in &self.0 {
            count_io(&mut offer, batch.offer_io);
            count_io(&mut total, batch.total);
        }
        (offer, total)
    }

    fn by_kind(&self) -> BTreeMap<Kind, Work<'_>> {
        let mut kinds = BTreeMap::<Kind, Work>::new();
        for call in self.0.iter().flat_map(|batch| &batch.calls) {
            kinds.entry(call.kind).or_default().add(call);
        }
        kinds
    }

    pub fn emit(&self, reading: Reading<'_>, width: u64) {
        self.check(reading.backend);
        let mut ranks: Vec<_> = (0..self.0.len()).collect();
        ranks.sort_unstable_by_key(|&index| (self.0[index].reply, index));
        for (pct, rank) in [(50, "p50"), (95, "p95"), (99, "p99"), (100, "slowest")] {
            let index = ranks[(pct * ranks.len()).div_ceil(100) - 1];
            reading.detail(
                "strict-100-rank",
                format_args!(r#""rank":"{rank}",{}"#, self.0[index].split(index + 1)),
            );
        }

        let (offer, total) = self.io();
        let reply: Duration = self.0.iter().map(|batch| batch.reply).sum();
        let offer_time: Duration = self.0.iter().map(|batch| batch.offer).sum();
        let service_time: Duration = self.0.iter().map(BatchWork::service_time).sum();
        let service_calls: usize = self.0.iter().map(|batch| batch.calls.len()).sum();
        reading.detail(
            "strict-100-summary",
            format_args!(
                r#""batches":{},"reply_ns":{},"offer_ns":{},"service_ns":{},"service_calls":{},"io":{},"offer_io":{}"#,
                self.0.len(),
                reply.as_nanos(),
                offer_time.as_nanos(),
                service_time.as_nanos(),
                service_calls,
                Traffic(total),
                Traffic(offer),
            ),
        );
        for (kind, work) in self.by_kind() {
            reading.detail(
                "strict-100-kind",
                format_args!(
                    r#""service_kind":"{kind}","calls":{},"ns":{},"io":{},"largest_call":{}"#,
                    work.count,
                    work.time.as_nanos(),
                    Traffic(work.io),
                    work.longest.unwrap(),
                ),
            );
        }

        let replies: Vec<_> = self.0.iter().map(|batch| ns(batch.reply)).collect();
        reading.samples("strict-100", &replies, total, width, 0);
        for (index, batch) in self.0.iter().enumerate() {
            reading.detail(
                "strict-100-batch",
                format_args!("{}", batch.split(index + 1)),
            );
            emit_calls(
                reading,
                "strict-100-service",
                format_args!(r#""batch":{}"#, index + 1),
                &batch.calls,
            );
        }
    }
}

pub(super) struct Drain {
    barrier: Option<BatchWork>,
    pub calls: Vec<Call>,
}

impl Drain {
    pub fn new(barrier: Option<BatchWork>) -> Self {
        Self {
            barrier,
            calls: Vec::new(),
        }
    }

    pub fn io(&self) -> FileIo {
        let mut total = self
            .barrier
            .as_ref()
            .map_or_else(FileIo::default, |batch| batch.total);
        for call in &self.calls {
            count_io(&mut total, call.io);
        }
        total
    }

    pub fn emit(&self, reading: Reading<'_>, phase: &str, elapsed: Duration) {
        let mut work = Work::default();
        let barrier_calls = self.barrier.as_ref().map_or(&[][..], |batch| &batch.calls);
        for call in barrier_calls.iter().chain(&self.calls) {
            work.add(call);
        }
        let count = work.count;
        let reply = elapsed.as_nanos();
        let service = work.time.as_nanos();
        let barrier = self.barrier.as_ref().map_or_else(
            || "null".to_string(),
            |batch| format!("{{{}}}", batch.split(0)),
        );
        reading.detail(
            &format!("{phase}-summary"),
            format_args!(
                r#""reply_ns":{reply},"offer_ns":{},"service_ns":{service},"service_calls":{count},"io":{},"barrier":{barrier},"largest_call":{}"#,
                reply - service,
                Traffic(self.io()),
                work.longest.unwrap(),
            ),
        );
        let phase = format!("{phase}-service");
        emit_calls(
            reading,
            &phase,
            format_args!(r#""stage":"barrier""#),
            barrier_calls,
        );
        emit_calls(
            reading,
            &phase,
            format_args!(r#""stage":"drain""#),
            &self.calls,
        );
    }
}

fn emit_calls(reading: Reading<'_>, phase: &str, source: fmt::Arguments<'_>, calls: &[Call]) {
    for (index, call) in calls.iter().enumerate() {
        reading.detail(
            phase,
            format_args!(r#"{source},"call":{},"service":{call}"#, index + 1),
        );
    }
}

fn ns(time: Duration) -> u64 {
    time.as_nanos().try_into().unwrap()
}

fn check_clock(reply: Duration, offer: Duration, service: Duration) -> Result<(), &'static str> {
    if reply == offer + service {
        Ok(())
    } else {
        Err("reply clock omits time accounted for by offer and service")
    }
}

pub(super) fn check() {
    let root = tempfile::tempdir().unwrap();
    for shape in ["mixed-3000", "mixed"] {
        let [native, sqlite] = ["native", "sqlite"].map(|backend| {
            let path = tempfile::tempdir_in(root.path()).unwrap();
            let run =
                |mode| workload::dispatch(mode, backend, shape, 0, path.path(), EditKind::Whole);
            run("fill");
            let reading = run("write-strict").unwrap();
            reading.batches.check(backend);
            reading.batches
        });
        assert_eq!(native.0.len(), sqlite.0.len());
        let busy = sqlite
            .0
            .iter()
            .find(|batch| batch.retries > 0)
            .expect("the real SQLite workload must run maintenance after Busy");
        assert!(busy.calls.iter().any(|call| call.kind == Kind::Checkpoint));
        // The old SQLite clock returned only offer time after a Busy retry.
        let refusal = check_clock(busy.offer, busy.offer, busy.service_time()).unwrap_err();
        println!(
            "{shape}: {} batches per store; SEED refused: {refusal}",
            sqlite.0.len()
        );
    }
}
