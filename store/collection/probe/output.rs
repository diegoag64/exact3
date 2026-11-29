use crate::{workload::count_io, FileIo};
use std::{
    fmt,
    io::{self, Write},
    time::{Duration, Instant},
};

use super::{
    rows::{Layout, Shape},
    store::{Asked, Backend, Commit, Given, Operation, Timed},
};

#[derive(Clone, Copy)]
pub(super) struct Label {
    pub backend: Backend,
    pub shape: Shape,
    pub layout: Layout,
    pub session: usize,
    pub rows: usize,
    pub edits: &'static str,
}

impl Label {
    pub fn line(
        self,
        out: &mut impl Write,
        phase: &str,
        fields: fmt::Arguments<'_>,
    ) -> io::Result<()> {
        let (backend, shape) = (self.backend.name(), self.shape.name());
        let layout = self.layout.name();
        writeln!(
            out,
            r#"{{"kind":"store","backend":"{backend}","shape":"{shape}","layout":"{layout}","session":{},"phase":"{phase}","edits":"{}","rows":{},{fields}}}"#,
            self.session, self.edits, self.rows
        )
    }
}

pub(super) struct Traffic(pub FileIo);

impl fmt::Display for Traffic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let io = self.0;
        write!(
            f,
            r#"{{"write_bytes":{},"barriers":{},"directory_syncs":{},"read_calls":{},"read_bytes":{},"write_calls":{}}}"#,
            io.write_bytes,
            io.sync_calls,
            io.directory_syncs,
            io.read_calls,
            io.read_bytes,
            io.write_calls
        )
    }
}

impl fmt::Display for Given {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            r#"{{"puts":{},"key_bytes":{},"value_bytes":{},"deletes":{},"field_puts":{}}}"#,
            self.puts, self.key_bytes, self.value_bytes, self.deletes, self.fields
        )
    }
}

impl fmt::Display for Asked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            r#"{{"store_calls":{},"gets":{},"ranges":{},"keys":{}}}"#,
            self.gets + self.ranges,
            self.gets,
            self.ranges,
            self.keys
        )
    }
}

#[derive(Default)]
pub(super) struct Totals {
    pub given: Given,
    pub io: FileIo,
}

impl Totals {
    pub fn add(&mut self, commit: &Commit) {
        self.given.puts += commit.given.puts;
        self.given.key_bytes += commit.given.key_bytes;
        self.given.value_bytes += commit.given.value_bytes;
        self.given.deletes += commit.given.deletes;
        self.given.fields += commit.given.fields;
        count_io(&mut self.io, commit.totals().1);
    }
}

pub(super) struct Reply {
    pub arrival: Instant,
    pub started: Instant,
    pub reply_ns: u64,
    pub commit: Commit,
    pub background_wait_ns: u64,
}

pub(super) struct Between {
    pub before_batch: usize,
    pub event: Timed,
}

struct BatchFields<'a> {
    batch: usize,
    reply: &'a Reply,
    origin: Instant,
    first: usize,
    last: usize,
}

impl fmt::Display for BatchFields<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Reply {
            arrival,
            started,
            reply_ns,
            commit,
            background_wait_ns,
        } = self.reply;
        let (arrival_ns, started_ns) = (ns(*arrival - self.origin), ns(*started - self.origin));
        let queued_ns = started_ns - arrival_ns;
        let calls = commit
            .events
            .iter()
            .filter(|event| matches!(event.operation, Operation::Maintain(_)));
        let service_ns = calls
            .clone()
            .map(|event| ns(event.end - event.start))
            .sum::<u64>()
            + background_wait_ns;
        let offer_ns = reply_ns - service_ns;
        let busy = commit
            .events
            .iter()
            .filter(|event| matches!(event.operation, Operation::Commit { busy: true, .. }))
            .count();
        let (offer, total) = commit.totals();
        write!(
            f,
            r#""batch":{},"reply_ns":{reply_ns},"offer_ns":{offer_ns},"service_ns":{service_ns},"service_calls":{},"busy_retries":{busy},"io":{},"offer_io":{},"given":{},"prepare_io":{},"arrival_ns":{arrival_ns},"started_ns":{started_ns},"queued_ns":{queued_ns},"background_wait_ns":{background_wait_ns},"first_worker_call":{},"last_worker_call":{}"#,
            self.batch,
            calls.count(),
            Traffic(total),
            Traffic(offer),
            commit.given,
            Traffic(commit.prepare_io),
            self.first,
            self.last
        )
    }
}

pub(super) fn ns(duration: Duration) -> u64 {
    duration.as_nanos().try_into().unwrap()
}

pub(super) fn event(origin: Instant, event: &Timed) -> impl fmt::Display + '_ {
    EventFields { origin, event }
}

struct EventFields<'a> {
    origin: Instant,
    event: &'a Timed,
}

impl fmt::Display for EventFields<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Timed {
            start,
            end,
            operation,
        } = self.event;
        let (started, ended) = (ns(*start - self.origin), ns(*end - self.origin));
        write!(f, r#""started_ns":{started},"ended_ns":{ended},"service":"#)?;
        match operation {
            Operation::Commit { io, busy } => write!(
                f,
                r#"{{"kind":"commit","ns":{},"io":{},"busy":{busy}}}"#,
                ns(*end - *start),
                Traffic(*io)
            ),
            Operation::Maintain(call) => write!(
                f,
                r#"{call},"read_calls":{},"read_bytes":{}"#,
                call.io.read_calls, call.io.read_bytes
            ),
        }
    }
}

pub(super) fn calls(
    label: Label,
    out: &mut impl Write,
    phase: &str,
    batch: usize,
    origin: Instant,
    offset: usize,
    commit: &Commit,
) -> io::Result<()> {
    for (i, call) in commit.events.iter().enumerate() {
        let number = i + 1;
        let worker_call = offset + number;
        label.line(
            out,
            phase,
            format_args!(
                r#""batch":{batch},"call":{number},"worker_call":{worker_call},{}"#,
                event(origin, call)
            ),
        )?;
    }
    Ok(())
}

pub(super) fn pace(
    label: Label,
    out: &mut impl Write,
    width: usize,
    period: Duration,
    origin: Instant,
    replies: &[Reply],
    between: &[Between],
) -> io::Result<()> {
    let phase = format!("isolated-{width}");
    let interval_ms = period.as_millis();
    label.line(
        out,
        &format!("{phase}-schedule"),
        format_args!(r#""rows_per_batch":{width},"interval_ms":{interval_ms}"#),
    )?;
    let batch_phase = format!("{phase}-batch");
    let service_phase = format!("{phase}-service");
    let between_phase = format!("{phase}-between-service");
    let mut totals = Totals::default();
    let mut between_io = FileIo::default();
    let mut between = between.iter().peekable();
    let mut worker = Vec::new();
    let mut first = 0;
    let mut fields = Vec::new();
    for (index, reply) in replies.iter().enumerate() {
        let batch = index + 1;
        while let Some(item) = between.next_if(|item| item.before_batch == batch) {
            worker.push(item.event.end);
            count_io(&mut between_io, item.event.io());
            label.line(
                out,
                &between_phase,
                format_args!(
                    r#""before_batch":{batch},"call":{},"worker_call":{},{}"#,
                    worker.len(),
                    worker.len(),
                    event(origin, &item.event)
                ),
            )?;
        }
        let offset = worker.len();
        worker.extend(reply.commit.events.iter().map(|event| event.end));
        while first + 1 < worker.len() && worker[first] <= reply.arrival {
            first += 1;
        }
        fields.push(BatchFields {
            batch,
            reply,
            origin,
            first: first + 1,
            last: worker.len(),
        });
        label.line(
            out,
            &batch_phase,
            format_args!("{}", fields.last().unwrap()),
        )?;
        calls(
            label,
            out,
            &service_phase,
            batch,
            origin,
            offset,
            &reply.commit,
        )?;
        totals.add(&reply.commit);
    }
    let rank_phase = format!("{phase}-rank");
    fields.sort_unstable_by_key(|field| (field.reply.reply_ns, field.batch));
    for (pct, rank) in [(50, "p50"), (95, "p95"), (99, "p99"), (100, "slowest")] {
        let i = (pct * fields.len()).div_ceil(100) - 1;
        label.line(
            out,
            &rank_phase,
            format_args!(r#""rank":"{rank}",{}"#, fields[i]),
        )?;
    }
    label.line(
        out,
        &format!("{phase}-summary"),
        format_args!(
            r#""batches":{},"given":{},"io":{},"between_io":{}"#,
            replies.len(),
            totals.given,
            Traffic(totals.io),
            Traffic(between_io)
        ),
    )
}
