use crate::{
    output::{self, Between, Label, Reply, Totals, Traffic},
    rows::{self, Edit, Shape, Version, COLLECTION, SOURCE},
    store::{self, Backend, Commit, Metered, Open, Timed},
    workload::{self, count_io},
    FileIo,
};
use exact_collection::Engine;
use exact_collection_api::{
    Ack, Advance, ApplyReply, Batch, Coverage, Delta, DeltaEdit, Durability, Mark, Page, Row,
    SourceState,
};
use exact_store_api::Store;
use std::{
    io::{self, Write},
    path::Path,
    time::{Duration, Instant},
};

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

const GRANT: u64 = 1;

type Probe<'a, S> = Engine<'static, Metered<'a, S>>;

fn batch(seq: u64, durability: Durability, deltas: impl IntoIterator<Item = DeltaEdit>) -> Batch {
    Batch {
        source: SOURCE,
        seq,
        durability,
        state: SourceState::Keep,
        deltas: deltas
            .into_iter()
            .map(|edit| Delta {
                collection: COLLECTION,
                edit,
            })
            .collect(),
    }
}

fn apply(engine: &mut Engine<'_, impl Store>, input: &Batch) -> Ack {
    match engine.source_grant(GRANT).apply(input) {
        ApplyReply::Accepted(ack) => ack,
        reply => panic!(
            "collection refused input at sequence {}: {reply:?}",
            input.seq
        ),
    }
}

struct History {
    shape: Shape,
    versions: Vec<Version>,
    seq: u64,
}

impl History {
    fn new(shape: Shape, rows: usize) -> Self {
        Self {
            shape,
            versions: vec![Version::default(); rows],
            seq: 0,
        }
    }

    fn fill(&mut self, engine: &mut Engine<'_, impl Store>) {
        let rows = self.versions.len();
        self.seq += 1;
        apply(
            engine,
            &batch(
                self.seq,
                Durability::Strict,
                [DeltaEdit::Mark(Mark {
                    span: rows::span(0..rows, rows),
                    coverage: Coverage::Loaded,
                })],
            ),
        );
        let chunk = self.shape.chunk(false);
        for (i, first) in (0..rows).step_by(chunk).enumerate() {
            self.seq += 1;
            let mode = match workload::durability(i) {
                exact_store_api::Durability::Strict => Durability::Strict,
                exact_store_api::Durability::Relaxed => Durability::Relaxed,
            };
            let input = batch(
                self.seq,
                mode,
                (first..rows.min(first + chunk))
                    .map(|id| DeltaEdit::Put(self.versions[id].row(self.shape, id))),
            );
            assert_eq!(
                apply(engine, &input).counts.inserted as usize,
                input.deltas.len()
            );
        }
    }

    fn input(&mut self, edit: Edit, width: usize, index: usize, mode: Durability) -> Batch {
        self.seq += 1;
        let rows = self.versions.len();
        batch(
            self.seq,
            mode,
            (0..width).map(|i| {
                let id = ((index * width + i) * 7_919) % rows;
                let version = &mut self.versions[id];
                version.edit(edit, id);
                DeltaEdit::Put(version.row(self.shape, id))
            }),
        )
    }

    fn age(&mut self, engine: &mut Engine<'_, impl Store>, edit: Edit) {
        for (width, count, mode) in [
            (1, 200, Durability::Strict),
            (1, 2_000, Durability::Relaxed),
            (100, 100, Durability::Strict),
        ] {
            for index in 0..count {
                apply(engine, &self.input(edit, width, index, mode.clone()));
            }
        }
    }

    fn row(&self, id: usize) -> Row {
        self.versions[id].row(self.shape, id)
    }
}

fn measured<S: Store>(engine: &mut Probe<'_, S>, input: &Batch) -> (Ack, Commit) {
    engine.store().measure();
    let ack = apply(engine, input);
    let commit = engine
        .store()
        .take_commit()
        .expect("apply must offer a byte-store commit");
    (ack, commit)
}

fn edit_once<S: Store>(engine: &mut Probe<'_, S>, input: &Batch, edit: Edit) -> Commit {
    let (ack, commit) = measured(engine, input);
    let expected = input.deltas.len() as u32;
    let identical = if edit == Edit::Same { expected } else { 0 };
    assert_eq!(
        (ack.counts.edited, ack.counts.identical),
        (expected - identical, identical)
    );
    assert_eq!(ack.seq, input.seq);
    commit
}

fn barrier(store: &mut Metered<'_, impl Store>) -> Commit {
    store.take_io();
    store.measure();
    store
        .commit(&Default::default(), exact_store_api::Durability::Strict)
        .unwrap();
    store.take_commit().unwrap()
}

fn rest(store: &mut Metered<'_, impl Store>) -> Vec<Timed> {
    let mut calls = Vec::new();
    loop {
        let more = store.maintain().unwrap();
        calls.push(store.take_maintenance().unwrap());
        if !more {
            return calls;
        }
        assert!(calls.len() < 1_000_000, "store did not reach rest");
    }
}

fn prepare<'a, S: Store>(
    open: &'a dyn Open<Store = S>,
    label: Label,
    edit: Edit,
) -> (Probe<'a, S>, History) {
    let mut engine = open.engine(label.layout);
    let mut history = History::new(label.shape, label.rows);
    history.fill(&mut engine);
    let mut store = engine.into_store();
    barrier(&mut store);
    rest(&mut store);
    let mut engine = Engine::new(label.layout.schema(), store).unwrap();
    history.age(&mut engine, edit);
    while engine.maintain().unwrap() {}
    engine.store().take_maintenance();
    engine.store().take_io();
    (engine, history)
}

#[derive(Clone, Copy)]
struct Schedule {
    width: usize,
    period: Duration,
    count: usize,
}

fn pace<S: Store>(
    open: &dyn Open<Store = S>,
    label: Label,
    edit: Edit,
    schedule: Schedule,
    out: &mut impl Write,
) -> io::Result<()> {
    let (mut engine, mut history) = prepare(open, label, edit);
    let Schedule {
        width,
        period,
        count,
    } = schedule;
    let mut replies = Vec::with_capacity(count);
    let mut between = Vec::new();
    let mut origin = None;
    for index in 0..count {
        let input = history.input(edit, width, index, Durability::Strict);
        let origin = *origin.get_or_insert_with(Instant::now);
        let arrival = if period.is_zero() {
            Instant::now()
        } else {
            origin + period * u32::try_from(index).unwrap()
        };
        let mut background_wait_ns = 0;
        if index != 0 && !period.is_zero() {
            while Instant::now() < arrival {
                let more = engine.maintain().unwrap();
                if let Some(event) = engine.store().take_maintenance() {
                    background_wait_ns = output::ns(event.end.saturating_duration_since(arrival));
                    between.push(Between {
                        before_batch: index + 1,
                        event,
                    });
                }
                if !more {
                    break;
                }
            }
            std::thread::sleep(arrival.saturating_duration_since(Instant::now()));
        }
        let started = Instant::now();
        let commit = edit_once(&mut engine, &input, edit);
        replies.push(Reply {
            arrival,
            started,
            reply_ns: output::ns(started.elapsed() + (started - arrival)),
            commit,
            background_wait_ns,
        });
    }
    let drain = rest(&mut engine.into_store());
    let origin = origin.unwrap();
    output::pace(label, out, width, period, origin, &replies, &between)?;
    end_work(label, out, "edit-rest", origin, &drain)
}

fn end_work(
    label: Label,
    out: &mut impl Write,
    phase: &str,
    origin: Instant,
    calls: &[Timed],
) -> io::Result<()> {
    let mut io = FileIo::default();
    let service = format!("{phase}-service");
    for (i, call) in calls.iter().enumerate() {
        count_io(&mut io, call.io());
        label.line(
            out,
            &service,
            format_args!(r#""call":{},{}"#, i + 1, output::event(origin, call)),
        )?;
    }
    let ns: u64 = calls
        .iter()
        .map(|call| output::ns(call.end - call.start))
        .sum();
    label.line(
        out,
        &format!("{phase}-summary"),
        format_args!(
            r#""service_calls":{},"ns":{ns},"io":{}"#,
            calls.len(),
            Traffic(io)
        ),
    )
}

fn visible<'a, S: Store>(
    engine: &'a Engine<'_, S>,
    lease: u64,
    first: usize,
    width: usize,
) -> impl Iterator<Item = &'a Row> {
    let key = rows::key(first);
    engine
        .current(lease)
        .unwrap()
        .rows()
        .skip_while(move |item| item.at.identity.key != key)
        .take(width)
        .map(|item| &item.row)
}

fn read<S: Store>(
    open: &dyn Open<Store = S>,
    label: Label,
    out: &mut impl Write,
) -> io::Result<()> {
    let (engine, history) = prepare(open, label, Edit::Field);
    drop(engine);
    let first = label.rows / 2 - 1;
    for (name, width) in [("point", 1), ("window", 100)] {
        let started = Instant::now();
        let mut engine = open.engine(label.layout);
        let open_ns = output::ns(started.elapsed());
        label.line(
            out,
            &format!("open-{name}"),
            format_args!(
                r#""ns":{open_ns},"io":{},"asked":{}"#,
                Traffic(engine.store().take_io()),
                engine.store().take_asked()
            ),
        )?;
        for temperature in ["cold", "warm"] {
            let started = Instant::now();
            let (elapsed, io) = if width == 1 {
                let row = engine
                    .lookup(COLLECTION, &rows::key(first))
                    .unwrap()
                    .unwrap();
                let elapsed = started.elapsed();
                let io = engine.store().take_io();
                assert_eq!(row, history.row(first));
                (elapsed, io)
            } else {
                let receipt = engine.open(rows::demand(first, width)).unwrap();
                let elapsed = started.elapsed();
                let io = engine.store().take_io();
                assert!(
                    visible(&engine, receipt.lease, first, width).eq((first..first + width)
                        .map(|id| history.row(id))
                        .collect::<Vec<_>>()
                        .iter())
                );
                engine.close(receipt.lease).unwrap();
                (elapsed, io)
            };
            let ns = output::ns(elapsed);
            let asked = engine.store().take_asked();
            label.line(
                out,
                &format!("{temperature}-{name}"),
                format_args!(
                    r#""ns":{ns},"rows_read":{width},"io":{},"asked":{asked}"#,
                    Traffic(io)
                ),
            )?;
        }
    }
    reclaim(open, label, first, out)
}

/// A hole over up to 1,000 rows, then every reclaim slice it owes, on a reopened handle.
fn reclaim<S: Store>(
    open: &dyn Open<Store = S>,
    label: Label,
    first: usize,
    out: &mut impl Write,
) -> io::Result<()> {
    let ids = first..label.rows.min(first + 1_000);
    let rows = ids.len();
    let mut engine = open.engine(label.layout);
    engine.store().take_io();
    engine.store().take_asked();
    engine.store().measure();
    let started = Instant::now();
    engine
        .mark_hole(COLLECTION, &rows::span(ids, label.rows))
        .unwrap();
    let hole_ns = output::ns(started.elapsed());
    let hole = engine.store().take_commit().expect("a hole commits");
    let mut io = hole.totals().1;
    count_io(&mut io, engine.store().take_io());
    let asked = engine.store().take_asked();
    label.line(
        out,
        "hole",
        format_args!(
            r#""ns":{hole_ns},"rows_hidden":{rows},"given":{},"io":{},"asked":{asked}"#,
            hole.given,
            Traffic(io)
        ),
    )?;
    let mut totals = Totals::default();
    let mut slices = 0;
    let started = Instant::now();
    loop {
        engine.store().measure();
        let more = engine.reclaim().unwrap();
        totals.add(&engine.store().take_commit().expect("a slice commits"));
        slices += 1;
        if !more {
            break;
        }
    }
    let ns = output::ns(started.elapsed());
    count_io(&mut totals.io, engine.store().take_io());
    let asked = engine.store().take_asked();
    label.line(
        out,
        "reclaim",
        format_args!(
            r#""ns":{ns},"rows_in_span":{rows},"slices":{slices},"given":{},"io":{},"asked":{asked}"#,
            totals.given,
            Traffic(totals.io)
        ),
    )
}

fn token(cursor: usize) -> Vec<u8> {
    if cursor == 0 {
        vec![]
    } else {
        (cursor as u64).to_be_bytes().into()
    }
}

fn page<S: Store>(
    engine: &mut Probe<'_, S>,
    shape: Shape,
    range: std::ops::Range<usize>,
    rows: usize,
    seq: u64,
) -> Commit {
    let ticket = engine
        .source_grant(GRANT)
        .begin_page(COLLECTION, rows::span(range.clone(), rows))
        .unwrap();
    assert_eq!(ticket.captured_seq, seq - 1);
    let next = token(range.end);
    let size = range.len();
    let mut input = batch(
        seq,
        if seq.is_multiple_of(10) {
            Durability::Strict
        } else {
            Durability::Relaxed
        },
        [DeltaEdit::Replace(Page {
            ticket,
            served_position: Some(next.clone()),
            rows: range
                .clone()
                .map(|id| Version::default().row(shape, id))
                .collect(),
        })],
    );
    input.state = SourceState::Advance(Advance {
        expected: token(range.start),
        next,
    });
    let (ack, commit) = measured(engine, &input);
    assert_eq!((ack.seq, ack.counts.inserted as usize), (seq, size));
    commit
}

fn sync<S: Store>(
    open: &dyn Open<Store = S>,
    label: Label,
    out: &mut impl Write,
) -> io::Result<()> {
    let mut engine = open.engine(label.layout);
    engine.store().take_io();
    let mut totals = Totals::default();
    let mut pages = Vec::new();
    let chunk = label.shape.chunk(true);
    let started = Instant::now();
    for (index, first) in (0..label.rows).step_by(chunk).enumerate() {
        let end = label.rows.min(first + chunk);
        let page_started = Instant::now();
        let commit = page(
            &mut engine,
            label.shape,
            first..end,
            label.rows,
            index as u64 + 1,
        );
        let elapsed = page_started.elapsed();
        engine.maintain().unwrap();
        let background = engine.store().take_maintenance().unwrap();
        totals.add(&commit);
        count_io(&mut totals.io, background.io());
        pages.push((end - first, elapsed, commit, background));
    }
    let mut store = engine.into_store();
    let barrier = barrier(&mut store);
    totals.add(&barrier);
    let drain = rest(&mut store);
    for call in &drain {
        count_io(&mut totals.io, call.io());
    }
    let ns = output::ns(started.elapsed());
    drop(store);

    let engine = open.engine(label.layout);
    let resumed = engine.resume(SOURCE).unwrap();
    assert_eq!(resumed.head, pages.len() as u64);
    assert_eq!(resumed.tokens, token(label.rows));
    for id in [0, label.rows / 2, label.rows - 1] {
        let row = engine.lookup(COLLECTION, &rows::key(id)).unwrap().unwrap();
        assert_eq!(row, Version::default().row(label.shape, id));
    }

    for (index, (rows, time, commit, background)) in pages.iter().enumerate() {
        let batch = index + 1;
        label.line(
            out,
            "first-sync-page",
            format_args!(
                r#""batch":{batch},"rows_in_page":{rows},"ns":{},"given":{},"io":{}"#,
                output::ns(*time),
                commit.given,
                Traffic(commit.totals().1)
            ),
        )?;
        output::calls(label, out, "first-sync-service", batch, started, 0, commit)?;
        label.line(
            out,
            "first-sync-between-service",
            format_args!(
                r#""after_batch":{batch},{}"#,
                output::event(started, background)
            ),
        )?;
    }
    output::calls(label, out, "first-sync-barrier", 0, started, 0, &barrier)?;
    end_work(label, out, "first-sync-rest", started, &drain)?;
    label.line(
        out,
        "first-sync-summary",
        format_args!(
            r#""pages":{},"ns":{ns},"given":{},"io":{}"#,
            pages.len(),
            totals.given,
            Traffic(totals.io)
        ),
    )
}

#[derive(Clone, Copy)]
enum Mode {
    Pace(Edit, Schedule),
    Read,
    Sync,
}

fn run_on<S: Store>(
    open: &dyn Open<Store = S>,
    label: Label,
    mode: Mode,
    out: &mut impl Write,
) -> io::Result<()> {
    match mode {
        Mode::Pace(edit, schedule) => pace(open, label, edit, schedule, out),
        Mode::Read => read(open, label, out),
        Mode::Sync => sync(open, label, out),
    }
}

#[cfg(not(test))]
const USAGE: &str = concat!(
    "usage: collection-probe DIRECTORY pace BACKEND SHAPE LAYOUT SESSION ROWS EDIT WIDTH INTERVAL_MS [REPLIES]\n",
    "       collection-probe DIRECTORY read|sync BACKEND SHAPE LAYOUT SESSION ROWS\n",
    "BACKEND native|sqlite, SHAPE small|large|mixed, LAYOUT inline|apart, ROWS 3000|24000,\n",
    "EDIT field|body|resize|same.\n",
    "WIDTH 100 (field also takes 1 and 10). INTERVAL_MS 0|200|100|50; REPLIES defaults to 300 at 0, otherwise 200.\n"
);

fn arguments(args: &[String]) -> Result<(&Path, Label, Mode), String> {
    let [root, mode, backend, shape, layout, session, rows, args @ ..] = args else {
        return Err(
            "choose a directory, mode, backend, shape, layout, session and row count".into(),
        );
    };
    let layout = layout.parse()?;
    let backend = Backend::ALL
        .into_iter()
        .find(|b| b.name() == backend)
        .ok_or("use native or sqlite")?;
    let shape = shape.parse()?;
    let session = session
        .parse()
        .map_err(|_| "SESSION must be a nonnegative integer")?;
    let rows = match rows.as_str() {
        "3000" => 3_000,
        "24000" => 24_000,
        _ => return Err("use 3000 or 24000 rows".into()),
    };
    let mode = match (mode.as_str(), args) {
        ("read", []) => Mode::Read,
        ("sync", []) => Mode::Sync,
        ("pace", [edit, width, interval, count @ ..]) if count.len() <= 1 => {
            let edit = edit.parse()?;
            let width = match (edit, width.as_str()) {
                (_, "100") => 100,
                (Edit::Field, "1") => 1,
                (Edit::Field, "10") => 10,
                _ => return Err("use width 100, or 1 or 10 for field".into()),
            };
            let interval = match interval.as_str() {
                "0" => 0,
                "200" => 200,
                "100" => 100,
                "50" => 50,
                _ => return Err("use interval 0, 200, 100 or 50 ms".into()),
            };
            let count = match count.first() {
                None if interval == 0 => 300,
                None => 200,
                Some(count) => count
                    .parse::<u32>()
                    .ok()
                    .filter(|n| (1..=300).contains(n))
                    .ok_or("REPLIES must be from 1 to 300")?
                    as usize,
            };
            Mode::Pace(
                edit,
                Schedule {
                    width,
                    period: Duration::from_millis(interval),
                    count,
                },
            )
        }
        _ => return Err("use pace, read or sync with the listed arguments".into()),
    };
    let edits = match mode {
        Mode::Pace(edit, _) => edit.name(),
        Mode::Read => "field",
        Mode::Sync => "none",
    };
    Ok((
        Path::new(root),
        Label {
            backend,
            shape,
            layout,
            session,
            rows,
            edits,
        },
        mode,
    ))
}

#[cfg(not(test))]
pub(super) fn run() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args == ["--help"] {
        print!("{USAGE}");
        return;
    }
    let (root, label, mode) = arguments(&args).unwrap_or_else(|error| panic!("{error}\n{USAGE}"));
    let path = tempfile::tempdir_in(root).unwrap();
    let mut out = io::BufWriter::new(io::stdout().lock());
    match label.backend {
        Backend::Native => store::native(path.path(), |open| run_on(open, label, mode, &mut out)),
        Backend::Sqlite => store::sqlite(path.path(), |open| run_on(open, label, mode, &mut out)),
    }
    .unwrap();
    out.flush().unwrap();
    path.close().unwrap();
}
