use super::*;
use crate::store::Given;
use exact_collection_api::Refusal as CollectionRefusal;
use exact_store_api::{
    Batch as ByteBatch, Durability as ByteDurability, Operation, Range, Refusal, Space,
};
use serde_json::Value as Json;

const EDITS: [(Edit, usize); 6] = [
    (Edit::Field, 100),
    (Edit::Body, 100),
    (Edit::Resize, 100),
    (Edit::Same, 100),
    (Edit::Field, 1),
    (Edit::Field, 10),
];

fn full_rows(given: Given, width: usize, shape: Shape, edit: Edit) -> Result<(), String> {
    let large = rows::LARGE as u64;
    let small = rows::SMALL as u64;
    let width = width as u64;
    let minimum = match shape {
        Shape::Small => width * small,
        Shape::Large => width * large,
        Shape::Mixed => width / 2 * (small + large) + width % 2 * small,
    };
    if given.value_bytes < minimum {
        return Err(format!(
            "full body bytes missing on {edit:?} {shape:?}: {} < {minimum}",
            given.value_bytes
        ));
    }

    let maximum = match shape {
        Shape::Small => width * 512,
        Shape::Large => width * (large + 512),
        Shape::Mixed => width.div_ceil(2) * (large + small + 1024),
    };
    if given.puts != width + 1 || given.key_bytes > 32 * (width + 1) || given.value_bytes >= maximum
    {
        return Err(format!(
            "put count or byte bound exceeded for {width} {shape:?} rows: {given:?}"
        ));
    }
    Ok(())
}

fn scan(engine: &mut Engine<'_, impl Store>, rows: usize) -> Vec<Row> {
    let mut all = Vec::new();
    for first in (0..rows).step_by(100) {
        let width = (rows - first).min(100);
        let receipt = engine.open(rows::demand(first, width)).unwrap();
        all.extend(visible(engine, receipt.lease, first, width).cloned());
        engine.close(receipt.lease).unwrap();
    }
    assert_eq!(all.len(), rows);
    all
}

fn transitions(open: &dyn Open<Store = impl Store>, shape: Shape, rows: usize) -> Vec<Vec<Row>> {
    let mut history = History::new(shape, rows);
    let mut engine = open.engine();
    history.fill(&mut engine);
    engine.store().take_io();
    EDITS
        .into_iter()
        .map(|(edit, width)| {
            let input = history.input(edit, width, 0, Durability::Strict);
            let result = edit_once(&mut engine, &input, edit);
            full_rows(result.given, width, shape, edit).unwrap();
            let result = scan(&mut engine, rows);
            assert!(result
                .iter()
                .cloned()
                .eq((0..rows).map(|id| history.row(id))));
            engine.store().take_io();
            result
        })
        .collect()
}

fn parity(native: &[Vec<Row>], sqlite: &[Vec<Row>]) -> Result<(), &'static str> {
    (native == sqlite)
        .then_some(())
        .ok_or("stores return different ordered rows")
}

#[test]
fn collection_edits_submit_the_bodies_to_both_stores() {
    for rows in [100, 800] {
        for shape in [Shape::Small, Shape::Large, Shape::Mixed] {
            let native = tempfile::tempdir().unwrap();
            let sqlite = tempfile::tempdir().unwrap();
            let native = store::native(native.path(), |open| transitions(open, shape, rows));
            let sqlite = store::sqlite(sqlite.path(), |open| transitions(open, shape, rows));
            parity(&native, &sqlite).unwrap();
        }
    }
}

enum WriteSeed {
    Whole,
    FieldOnly,
    ExtraPut,
}

// Seed the byte-store input immediately above the real probe meter.
struct SeededOffer<S> {
    store: S,
    seed: WriteSeed,
}

impl<S: Store> Store for SeededOffer<S> {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, Refusal> {
        self.store.get(key)
    }

    fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<Vec<u8>>>, Refusal> {
        self.store.get_many(keys)
    }

    fn range(
        &self,
        range: Range<'_>,
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<(), Refusal> {
        self.store.range(range, visit)
    }

    fn commit(&mut self, batch: &ByteBatch, mode: ByteDurability) -> Result<(), Refusal> {
        let projected = match self.seed {
            WriteSeed::Whole => return self.store.commit(batch, mode),
            WriteSeed::FieldOnly => {
                let head = exact_collection::storage::head_key(SOURCE);
                ByteBatch::new(batch.entries().map(|(key, value)| {
                    let value = value.expect("field edit has only puts");
                    let value = if key == head {
                        value.to_vec()
                    } else {
                        1_u64.to_be_bytes().into()
                    };
                    Operation::Put(key.into(), value)
                }))
            }
            WriteSeed::ExtraPut => ByteBatch::new(
                batch
                    .entries()
                    .map(|(key, value)| {
                        Operation::Put(key.into(), value.expect("field edit has only puts").into())
                    })
                    .chain([Operation::Put(b"extra".to_vec(), vec![0])]),
            ),
        }
        .unwrap();
        self.store.commit(&projected, mode)
    }

    fn maintain(&mut self) -> Result<bool, Refusal> {
        self.store.maintain()
    }

    fn space(&self) -> Result<Space, Refusal> {
        self.store.space()
    }
}

fn seed_write(seed: WriteSeed) -> Given {
    let path = tempfile::tempdir().unwrap();
    store::native(path.path(), |open| {
        let mut history = History::new(Shape::Large, 100);
        let mut engine = Engine::new(
            &rows::SCHEMA,
            SeededOffer {
                store: open.open(),
                seed: WriteSeed::Whole,
            },
        )
        .unwrap();
        history.fill(&mut engine);
        let mut store = engine.into_store();
        store.seed = seed;
        store.store.measure();
        let mut engine = Engine::new(&rows::SCHEMA, store).unwrap();
        let ack = apply(
            &mut engine,
            &history.input(Edit::Field, 100, 0, Durability::Strict),
        );
        assert_eq!(ack.counts.edited, 100);
        engine.store().store.take_commit().unwrap().given
    })
}

#[test]
fn seeded_field_only_writes_fail_the_body_floor() {
    let given = seed_write(WriteSeed::FieldOnly);
    assert_eq!(given.value_bytes, 808);
    let error = full_rows(given, 100, Shape::Large, Edit::Field).unwrap_err();
    assert!(error.starts_with("full body bytes missing"), "{error}");
    println!("{error}");
}

#[test]
fn seeded_extra_put_fails_the_work_bound() {
    let given = seed_write(WriteSeed::ExtraPut);
    assert_eq!(given.puts, 102);
    let error = full_rows(given, 100, Shape::Large, Edit::Field).unwrap_err();
    assert!(
        error.starts_with("put count or byte bound exceeded"),
        "{error}"
    );
    println!("{error}");
}

#[test]
fn seeded_edit_omitted_from_one_store_fails_the_full_scan() {
    fn run(open: &dyn Open<Store = impl Store>, skip: bool) -> Vec<Vec<Row>> {
        let mut engine = open.engine();
        let mut history = History::new(Shape::Small, 100);
        history.fill(&mut engine);
        if !skip {
            let input = history.input(Edit::Field, 100, 0, Durability::Strict);
            edit_once(&mut engine, &input, Edit::Field);
        }
        vec![scan(&mut engine, 100)]
    }
    let native = tempfile::tempdir().unwrap();
    let sqlite = tempfile::tempdir().unwrap();
    let native = store::native(native.path(), |open| run(open, false));
    let sqlite = store::sqlite(sqlite.path(), |open| run(open, true));
    println!("{}", parity(&native, &sqlite).unwrap_err());
}

#[test]
fn refusal_and_cancelled_page_offer_no_puts() {
    fn exercise(open: &dyn Open<Store = impl Store>) {
        let mut engine = open.engine();
        let mut history = History::new(Shape::Small, 100);
        history.fill(&mut engine);
        let head = engine.resume(SOURCE).unwrap();
        let before = scan(&mut engine, 100);
        let mut input = history.input(Edit::Field, 10, 0, Durability::Strict);
        input.seq += 1;
        engine.store().measure();
        assert!(matches!(
            engine.source_grant(GRANT).apply(&input),
            ApplyReply::Refused(CollectionRefusal::Gap(seq)) if seq == head.head + 1
        ));
        assert!(engine.store().take_commit().is_none());

        let mut grant = engine.source_grant(GRANT);
        let ticket = grant
            .begin_page(COLLECTION, rows::span(0..100, 100))
            .unwrap();
        grant.cancel_page(&ticket).unwrap();
        let input = batch(
            head.head + 1,
            Durability::Strict,
            [DeltaEdit::Replace(Page {
                ticket,
                served_position: None,
                rows: vec![],
            })],
        );
        engine.store().measure();
        assert!(matches!(
            engine.source_grant(GRANT).apply(&input),
            ApplyReply::Refused(CollectionRefusal::StaleTicket)
        ));
        assert!(engine.store().take_commit().is_none());
        assert_eq!(engine.resume(SOURCE).unwrap(), head);
        assert_eq!(scan(&mut engine, 100), before);
    }
    let native = tempfile::tempdir().unwrap();
    store::native(native.path(), exercise);
    let sqlite = tempfile::tempdir().unwrap();
    store::sqlite(sqlite.path(), exercise);
}

fn lines(bytes: &[u8]) -> Vec<Json> {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn phase<'a>(lines: &'a [Json], phase: &'a str) -> impl Iterator<Item = &'a Json> {
    lines.iter().filter(move |line| line["phase"] == phase)
}

fn matches_total(
    records: &[Json],
    batch: &str,
    summary: &str,
    fields: &[(&str, &str)],
) -> Result<(), String> {
    let summary = phase(records, summary).next().expect("summary");
    for &(group, field) in fields {
        let sum: u64 = phase(records, batch)
            .map(|line| line[group][field].as_u64().unwrap())
            .sum();
        if summary[group][field] != sum {
            return Err(format!("{group}.{field} does not sum to {sum}"));
        }
    }
    Ok(())
}

const TOTAL_FIELDS: &[(&str, &str)] = &[
    ("given", "puts"),
    ("given", "key_bytes"),
    ("given", "value_bytes"),
    ("io", "write_bytes"),
    ("io", "barriers"),
    ("io", "directory_syncs"),
];

fn pace_records(open: &dyn Open<Store = impl Store>, backend: Backend) -> Vec<Json> {
    let mut out = Vec::new();
    let label = Label {
        backend,
        shape: Shape::Small,
        session: 1,
        rows: 200,
        edits: "field",
    };
    let schedule = Schedule {
        width: 100,
        period: Duration::from_millis(50),
        count: 3,
    };
    run_on(open, label, Mode::Pace(Edit::Field, schedule), &mut out).unwrap();
    let records = lines(&out);
    assert_eq!(phase(&records, "isolated-100-batch").count(), 3);
    assert_eq!(phase(&records, "isolated-100-rank").count(), 4);
    let mut worker: Vec<_> = records
        .iter()
        .filter_map(|line| line["worker_call"].as_u64())
        .collect();
    worker.sort_unstable();
    assert!(worker.iter().copied().eq(1..=worker.len() as u64));
    for batch in phase(&records, "isolated-100-batch") {
        let calls: Vec<_> = phase(&records, "isolated-100-service")
            .filter(|call| call["batch"] == batch["batch"])
            .collect();
        let commits = calls
            .iter()
            .filter(|call| call["service"]["kind"] == "commit")
            .count();
        assert_eq!(commits as u64, 1 + batch["busy_retries"].as_u64().unwrap());
        assert_eq!(
            (calls.len() - commits) as u64,
            batch["service_calls"].as_u64().unwrap()
        );
        assert_eq!(
            batch["last_worker_call"],
            calls.last().unwrap()["worker_call"]
        );
        let first = batch["first_worker_call"].as_u64().unwrap();
        assert!(first > 0 && first <= calls[0]["worker_call"].as_u64().unwrap());
        for field in ["write_bytes", "barriers", "directory_syncs"] {
            let sum: u64 = calls
                .iter()
                .map(|call| call["service"]["io"][field].as_u64().unwrap())
                .sum();
            assert_eq!(
                batch["io"][field],
                sum + batch["prepare_io"][field].as_u64().unwrap()
            );
        }
    }
    records
}

#[test]
fn probe_lines_roundtrip_given_and_written_totals() {
    let native = tempfile::tempdir().unwrap();
    let sqlite = tempfile::tempdir().unwrap();
    for records in [
        store::native(native.path(), |open| pace_records(open, Backend::Native)),
        store::sqlite(sqlite.path(), |open| pace_records(open, Backend::Sqlite)),
    ] {
        matches_total(
            &records,
            "isolated-100-batch",
            "isolated-100-summary",
            TOTAL_FIELDS,
        )
        .unwrap();
    }
}

#[test]
fn seeded_summary_with_a_missing_byte_fails_roundtrip() {
    let sqlite = tempfile::tempdir().unwrap();
    let mut records = store::sqlite(sqlite.path(), |open| pace_records(open, Backend::Sqlite));
    let summary = records
        .iter_mut()
        .find(|line| line["phase"] == "isolated-100-summary")
        .unwrap();
    let value = summary["given"]["value_bytes"].as_u64().unwrap();
    summary["given"]["value_bytes"] = (value - 1).into();
    let altered = records
        .into_iter()
        .map(|line| line.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let refusal = matches_total(
        &lines(altered.as_bytes()),
        "isolated-100-batch",
        "isolated-100-summary",
        TOTAL_FIELDS,
    )
    .unwrap_err();
    assert!(refusal.starts_with("given.value_bytes does not sum"));
    println!("{refusal}");
}

#[test]
fn first_sync_and_reopened_reads_emit_counts() {
    fn exercise(open: &dyn Open<Store = impl Store>, backend: Backend, mode: Mode) {
        let mut out = Vec::new();
        let label = Label {
            backend,
            shape: Shape::Mixed,
            session: 1,
            rows: 800,
            edits: "none",
        };
        run_on(open, label, mode, &mut out).unwrap();
        let records = lines(&out);
        match mode {
            Mode::Sync => {
                let rows: u64 = phase(&records, "first-sync-page")
                    .map(|line| line["rows_in_page"].as_u64().unwrap())
                    .sum();
                assert_eq!(rows, 800);
                matches_total(
                    &records,
                    "first-sync-page",
                    "first-sync-summary",
                    &TOTAL_FIELDS[..3],
                )
                .unwrap();
                let summary = phase(&records, "first-sync-summary").next().unwrap();
                for field in ["write_bytes", "barriers", "directory_syncs"] {
                    let sum: u64 = [
                        "first-sync-service",
                        "first-sync-between-service",
                        "first-sync-barrier",
                        "first-sync-rest-service",
                    ]
                    .into_iter()
                    .flat_map(|name| phase(&records, name))
                    .map(|line| line["service"]["io"][field].as_u64().unwrap())
                    .sum();
                    assert_eq!(summary["io"][field], sum);
                }
                assert!(summary["io"]["write_bytes"].as_u64().unwrap() >= 400 * 16_384);
            }
            Mode::Read => {
                for name in ["cold-point", "warm-point", "cold-window", "warm-window"] {
                    let sample = phase(&records, name).next().unwrap();
                    assert_eq!(
                        sample["rows_read"],
                        if name.ends_with("point") { 1 } else { 100 }
                    );
                    let reads = sample["io"]["read_calls"].as_u64().unwrap();
                    let bytes = sample["io"]["read_bytes"].as_u64().unwrap();
                    assert_eq!(reads == 0, bytes == 0);
                }
            }
            Mode::Pace(..) => unreachable!(),
        }
    }
    for mode in [Mode::Sync, Mode::Read] {
        let native = tempfile::tempdir().unwrap();
        store::native(native.path(), |open| exercise(open, Backend::Native, mode));
        let sqlite = tempfile::tempdir().unwrap();
        store::sqlite(sqlite.path(), |open| exercise(open, Backend::Sqlite, mode));
    }
}

#[test]
fn command_cells_default_to_the_declared_schedules() {
    for (interval, count) in [("0", 300), ("200", 200), ("100", 200), ("50", 200)] {
        let args = [
            ".", "pace", "native", "mixed", "1", "24000", "field", "100", interval,
        ]
        .map(str::to_owned);
        let (_, label, mode) = arguments(&args).unwrap();
        assert_eq!(label.rows, 24_000);
        let Mode::Pace(Edit::Field, schedule) = mode else {
            panic!("expected field schedule")
        };
        assert_eq!((schedule.width, schedule.count), (100, count));
    }
}

#[test]
fn a_reply_names_calls_from_before_its_apply() {
    use crate::store::Operation as WorkerOperation;

    let first = Instant::now();
    let at = |n| first + Duration::from_nanos(n);
    let event = |start, end| Timed {
        start: at(start),
        end: at(end),
        operation: WorkerOperation::Commit {
            io: FileIo::default(),
            busy: false,
        },
    };
    let reply = |arrival, started, begin, end, reply_ns, background_wait_ns| Reply {
        arrival: at(arrival),
        started: at(started),
        reply_ns,
        commit: Commit {
            given: Given::default(),
            prepare_io: FileIo::default(),
            events: vec![event(begin, end)],
        },
        background_wait_ns,
    };
    let replies = [
        reply(0, 0, 10, 30, 40, 0),
        reply(15, 45, 46, 50, 40, 0),
        reply(70, 95, 96, 100, 35, 20),
    ];
    let between = [Between {
        before_batch: 3,
        event: event(60, 90),
    }];
    let label = Label {
        backend: Backend::Native,
        shape: Shape::Mixed,
        session: 1,
        rows: 100,
        edits: "field",
    };
    let mut out = Vec::new();
    output::pace(
        label,
        &mut out,
        100,
        Duration::from_millis(50),
        first,
        &replies,
        &between,
    )
    .unwrap();
    let records = lines(&out);
    let ranges: Vec<_> = phase(&records, "isolated-100-batch")
        .map(|batch| {
            (
                batch["first_worker_call"].as_u64().unwrap(),
                batch["last_worker_call"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(ranges, [(1, 1), (1, 2), (3, 4)]);
}
