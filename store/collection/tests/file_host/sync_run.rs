use super::{
    sync_clock::{self, Due, Input, Sample, Schedule},
    sync_data::{archive, retired_row, token, Case, GRANT, RETIRED, VISIBLE},
    sync_reopen::{self, Archive, Ledger},
    sync_store::{SessionStore, StoreTime},
    sync_work::{self, Limit, Work},
};
use crate::{consumer::Consumer, fixture::*};
use exact_collection::Engine;
use exact_collection_api::*;
use exact_store_api::Store;
use std::{
    ops::Range,
    time::{Duration, Instant},
};

pub(super) type Session<S> = Engine<'static, SessionStore<S>>;

pub(super) fn accepted(reply: ApplyReply) -> Ack {
    let ApplyReply::Accepted(ack) = reply else {
        panic!("first sync source refused: {reply:?}");
    };
    ack
}

pub(super) fn setup<S: Store>(store: S) -> Session<S> {
    let mut engine = Engine::new(&SCHEMA, SessionStore::new(store)).unwrap();
    accepted(
        engine.source_grant(GRANT).apply(&batch(
            1,
            (0..RETIRED)
                .map(|index| archive(DeltaEdit::Put(retired_row(index))))
                .chain([archive(DeltaEdit::Mark(Mark {
                    span: all(),
                    coverage: Coverage::Loaded,
                }))]),
        )),
    );
    engine.maintain().unwrap();
    engine.store().take();
    engine
}

pub(super) fn capture<S: Store>(
    engine: &mut Session<S>,
    case: Case,
    ledger: &Ledger,
    rows: Range<usize>,
    durability: Durability,
    grant: u64,
) -> Batch {
    let ticket = engine
        .source_grant(grant)
        .begin_page(MESSAGES, case.span(rows.clone()))
        .unwrap();
    assert_eq!(ticket.captured_seq, ledger.head);
    let next = token(ledger.cursor + rows.len());
    Batch {
        source: CHAT,
        seq: ledger.head + 1,
        state: SourceState::Advance(Advance {
            expected: token(ledger.cursor),
            next: next.clone(),
        }),
        durability,
        deltas: vec![delta(DeltaEdit::Replace(Page {
            ticket,
            served_position: Some(next),
            rows: if case.reverse {
                rows.rev().map(|at| case.row(at, false)).collect()
            } else {
                rows.map(|at| case.row(at, false)).collect()
            },
        }))],
    }
}

pub(super) fn hole<S: Store>(engine: &mut Session<S>, ledger: &mut Ledger, work: &mut Work) {
    let input = batch(
        ledger.head + 1,
        [archive(DeltaEdit::Mark(Mark {
            span: all(),
            coverage: Coverage::Hole,
        }))],
    );
    accepted(engine.source_grant(GRANT).apply(&input));
    ledger.head += 1;
    ledger.archive = Archive::Detached(0);
    let counts = engine.store().take();
    assert_eq!(
        (
            counts.primary_seeks,
            counts.primary_bytes,
            counts.order_reads
        ),
        (0, 0, 0)
    );
    assert!(counts.submitted_bytes <= 4_096);
    work.record(
        "standalone hole",
        counts,
        Limit {
            seeks: 5,
            returned: 5,
            submitted: 5,
        },
    )
    .unwrap();
}

pub(super) fn reclaim<S: Store>(
    engine: &mut Session<S>,
    ledger: &mut Ledger,
    work: &mut Work,
) -> bool {
    let Archive::Detached(first) = ledger.archive else {
        panic!("no detached archive to reclaim");
    };
    let more = engine.reclaim().unwrap();
    let counts = engine.store().take();
    let (r, c) = (counts.order_reads, counts.cut_reads);
    assert!(r + c <= 1_000);
    assert_eq!(
        (counts.primary_seeks, counts.primary_bytes, counts.receipts),
        (0, 0, 0)
    );
    assert!(first + r <= RETIRED, "reclaim repeated a detached position");
    // The cut that governed a preceding slice is carried in its cursor. It
    // can be retired by this slice without another read.
    let carried_cut = usize::from(first != 0);
    work.record("reclaim slice", counts, Limit::reclaim(r, c + carried_cut))
        .unwrap();
    ledger.archive = if more {
        Archive::Detached(first + r)
    } else {
        assert_eq!(first + r, RETIRED);
        Archive::Drained
    };
    more
}

pub(super) struct Run<Io> {
    pub work: Work,
    pub bulk: usize,
    pub samples: Vec<Sample>,
    pub barrier: Duration,
    pub rest: Duration,
    pub apply: Duration,
    pub source: Duration,
    pub store: StoreTime,
    pub io: Io,
    pub input_bytes: usize,
    pub live_bytes: usize,
    pub min_packet: usize,
    pub max_packet: usize,
}

struct Driver<S> {
    case: Case,
    engine: Session<S>,
    ledger: Ledger,
    consumer: Consumer,
    lease: u64,
    work: Work,
    source: Duration,
    apply: Duration,
    min_packet: usize,
    max_packet: usize,
}

impl<S: Store> Driver<S> {
    fn new(case: Case, mut engine: Session<S>) -> Self {
        let demand = demand(Anchor::Start);
        let receipt = engine.open_for(GRANT, demand.clone()).unwrap();
        let lease = receipt.lease;
        let mut consumer = Consumer::default();
        present(&mut engine, &mut consumer, &demand, receipt, false);
        assert!(consumer.answer().unwrap().rows.is_empty());
        engine.store().take();
        Self {
            case,
            engine,
            ledger: Ledger::default(),
            consumer,
            lease,
            work: Work::default(),
            source: Duration::ZERO,
            apply: Duration::ZERO,
            min_packet: usize::MAX,
            max_packet: 0,
        }
    }

    fn fill(&mut self, count: usize, durability: Durability) -> Range<usize> {
        let rows = self.case.next(self.ledger.cursor, count);
        assert!(!rows.is_empty());
        let start = Instant::now();
        let input = capture(
            &mut self.engine,
            self.case,
            &self.ledger,
            rows.clone(),
            durability.clone(),
            GRANT,
        );
        self.source += start.elapsed();
        self.work
            .record(
                "page capture",
                self.engine.store().take(),
                Limit {
                    seeks: 1,
                    returned: 1,
                    submitted: 0,
                },
            )
            .unwrap();
        let start = Instant::now();
        let ack = accepted(self.engine.source_grant(GRANT).apply(&input));
        self.apply += start.elapsed();
        assert_eq!((ack.seq, ack.durability), (input.seq, durability));
        assert_eq!(
            ack.counts,
            Counts {
                inserted: rows.len() as u32,
                ..Counts::default()
            }
        );
        let counts = self.engine.store().take();
        assert_eq!(counts.commits, 1);
        let packet = 4 + 2 * counts.submitted + counts.submitted_bytes;
        self.min_packet = self.min_packet.min(packet);
        self.max_packet = self.max_packet.max(packet);
        sync_work::page(&mut self.work, counts, rows.len()).unwrap();
        self.ledger.accept_page(rows.clone());
        rows
    }

    fn edit(&mut self) -> Instant {
        let at = if self.case.reverse {
            self.case.rows - 1
        } else {
            0
        };
        let changed = !self.ledger.edited(at);
        let input = batch(
            self.ledger.head + 1,
            [delta(DeltaEdit::Put(self.case.row(at, changed)))],
        );
        let ack = self.engine.source_grant(GRANT).apply(&input);
        let replied = Instant::now();
        let ack = accepted(ack);
        assert_eq!(
            ack.counts,
            Counts {
                edited: 1,
                ..Counts::default()
            }
        );
        assert_eq!((ack.seq, ack.durability), (input.seq, Durability::Strict));
        self.ledger.head = ack.seq;
        self.ledger.edit = Some((at, ack.seq, changed));
        sync_work::point(&mut self.work, self.engine.store().take()).unwrap();
        replied
    }

    fn service(&mut self, start: Instant, due: Due) -> Sample {
        let issued = start.elapsed();
        let reply = match due.input {
            Input::Edit => self.edit(),
            Input::Demand => self.demand(due.at.as_millis()),
        };
        due.reply(issued, reply.duration_since(start))
    }

    fn demand(&mut self, due_ms: u128) -> Instant {
        let visible = if due_ms == 0 {
            self.fill(VISIBLE, Durability::Relaxed)
        } else {
            self.case
                .target(self.ledger.cursor, (due_ms / 250).is_multiple_of(2))
        };
        let demand = self.case.demand(visible.clone());
        let previous = self.consumer.answer().unwrap().rows.len();
        let receipt = self
            .engine
            .move_to(self.lease, demand.clone())
            .unwrap()
            .expect("50-row move did not present a receipt");
        let presented = present(&mut self.engine, &mut self.consumer, &demand, receipt, true);
        let answer = self.consumer.answer().unwrap();
        let Anchor::At(at) = &demand.anchor else {
            unreachable!()
        };
        assert_eq!(answer.anchor.as_ref(), Some(at));
        let filled = self.case.filled(self.ledger.cursor);
        let mut found = 0;
        let mut last = None;
        for row in &answer.rows {
            let Value::Number(number) = row.at.position.order[1] else {
                unreachable!()
            };
            let index = number as usize;
            assert!(filled.contains(&index));
            assert!(last.is_none_or(|last| index == last + 1));
            last = Some(index);
            assert_eq!(row.row, self.case.row(index, self.ledger.edited(index)));
            assert_eq!(row.at.position, self.case.position(index));
            assert_eq!(row.at.identity.key, row.at.position.key);
            assert_eq!(row.at.identity.collection, MESSAGES);
            found += usize::from(visible.contains(&index));
        }
        assert_eq!(found, VISIBLE, "demand did not present all 50 rows");
        let cold = if self.case.reverse {
            visible.start.saturating_sub(129)..filled.end.min(visible.end + 51)
        } else {
            visible.start.saturating_sub(51)..filled.end.min(visible.end + 129)
        };
        let cold = cold.start.max(filled.start)..cold.end;
        let e = previous + cold.len();
        let g = self.ledger.pages.range(cold.clone()).count() + 2;
        let counts = self.engine.store().take();
        assert_eq!((counts.publication_attempts, counts.receipts), (1, 1));
        assert!(counts.receipt_bytes <= 128 + 8 * 1_024 + 2 * e * (entry_bytes(self.case) + 32));
        self.work
            .record("window move", counts, Limit::window(e, g))
            .unwrap();
        presented
    }
}

fn present<S: Store>(
    engine: &mut Session<S>,
    consumer: &mut Consumer,
    demand: &Demand,
    receipt: Receipt,
    counted: bool,
) -> Instant {
    let lease = receipt.lease;
    let generation = engine.demand_generation(lease).unwrap();
    let bytes = encode(&SCHEMA, &receipt).unwrap();
    consumer
        .apply(
            decode(&SCHEMA, &bytes).unwrap(),
            (GRANT, lease, generation),
            demand,
            consumer.base() + 1,
        )
        .unwrap();
    let presented = Instant::now();
    if counted {
        engine.store().receipt(&bytes);
    }
    assert!(engine
        .return_credit(lease, consumer.base())
        .unwrap()
        .is_none());
    presented
}

fn entry_bytes(case: Case) -> usize {
    case.body_bytes(1) + 3 * 1_024
}

pub(super) fn run<S: Store, Io>(
    case: Case,
    open: impl Fn() -> S,
    meter: impl Fn(&S) -> Io,
) -> Run<Io> {
    let mut driver = Driver::new(case, setup(open()));
    driver.engine.store().observe(&meter);
    let setup_time = driver.engine.store().time();
    let mut schedule = Schedule::default();
    let mut samples = Vec::new();
    let mut bulk = 1_usize;
    let mut barrier = None;
    let mut marked = false;
    let mut more_reclaim = false;
    let started = Instant::now();
    // The first batch makes a runway before the first input arrives. Both
    // inputs are already due, including any time spent waiting for that batch.
    let first = case.chunk() - VISIBLE - if case.reverse { 1 } else { 2 };
    driver.fill(first, Durability::Relaxed);
    let rest = loop {
        if let Some(due) = schedule.next(started.elapsed()) {
            samples.push(driver.service(started, due));
            continue;
        }
        if driver.ledger.cursor != case.rows {
            bulk += 1;
            let durability = if bulk.is_multiple_of(10) {
                Durability::Strict
            } else {
                Durability::Relaxed
            };
            let count = if bulk == 2 { 1 } else { case.chunk() };
            driver.fill(count, durability);
            continue;
        }
        if barrier.is_none() {
            driver.engine.store().barrier();
            barrier = Some(started.elapsed());
            let counts = driver.engine.store().take();
            assert_eq!((counts.commits, counts.barriers), (1, 1));
            driver
                .work
                .record("strict barrier", counts, Limit::default())
                .unwrap();
            continue;
        }
        if !marked {
            hole(&mut driver.engine, &mut driver.ledger, &mut driver.work);
            marked = true;
            more_reclaim = true;
            continue;
        }
        if more_reclaim {
            more_reclaim = reclaim(&mut driver.engine, &mut driver.ledger, &mut driver.work);
            continue;
        }
        let no_debt = !driver.engine.store().debt();
        assert!(!driver.engine.reclaim().unwrap());
        if no_debt {
            driver.engine.maintain().unwrap();
        }
        let replied = started.elapsed();
        driver
            .work
            .record("rest probe", driver.engine.store().take(), Limit::default())
            .unwrap();
        if no_debt {
            // Include anything that became due while the last probe was busy.
            if let Some(due) = schedule.next(replied) {
                samples.push(driver.service(started, due));
            } else {
                break replied;
            }
        }
    };
    sync_clock::verify(&samples, rest).unwrap();
    driver.work.through_rest(entry_bytes(case));
    assert!(driver.min_packet <= 4_096 && driver.max_packet > 4_096);
    let io = driver.engine.store().observe(meter);
    let store = driver.engine.store().time();
    drop(driver.engine);
    let reopened = Engine::new(&SCHEMA, open()).unwrap();
    let cursor = sync_reopen::resume(&reopened, &driver.ledger).unwrap();
    assert_eq!(cursor, case.rows);
    let live_bytes = sync_reopen::verify(&reopened, case, &driver.ledger);
    let input_bytes = (0..case.rows).map(|at| case.body_bytes(at)).sum();
    Run {
        work: driver.work,
        bulk,
        samples,
        barrier: barrier.unwrap(),
        rest,
        apply: driver.apply,
        source: driver.source,
        store: StoreTime {
            commit: store.commit - setup_time.commit,
            maintenance: store.maintenance - setup_time.maintenance,
        },
        io,
        input_bytes,
        live_bytes,
        min_packet: driver.min_packet,
        max_packet: driver.max_packet,
    }
}

#[test]
fn first_sync_controls() {
    use exact_store_api::StoreDirectory;
    use exact_store_file_host::Directory;
    use exact_store_sqlite::SqliteDirectory;

    for rows in [1_000, 8_000] {
        let case = Case {
            rows,
            mixed: false,
            scattered: rows == 8_000,
            reverse: rows == 8_000,
        };
        let directory = Directory::default();
        let files = tempfile::tempdir().unwrap();
        let sqlite = tempfile::tempdir().unwrap();
        let files = run(case, || directory.open(files.path(), 1).unwrap(), |_| ());
        let sqlite = run(
            case,
            || SqliteDirectory::open_exclusive(sqlite.path(), 1).unwrap(),
            |_| (),
        );
        for (backend, result) in [("files", files), ("sqlite", sqlite)] {
            println!(
                "{} {backend}: {:?} / {:?} seeks, returns, writes in {:?} (barrier {:?}), {} bulk, {} inputs, {}/{} input/live bytes, packets {}–{} bytes, source {:?}, apply {:?}, commit {:?}, maintenance {:?}, io {:?}",
                case.label(), result.work.actual, result.work.limit, result.rest, result.barrier, result.bulk,
                result.samples.len(), result.input_bytes, result.live_bytes, result.min_packet, result.max_packet, result.source, result.apply,
                result.store.commit, result.store.maintenance, result.io
            );
        }
    }
}
