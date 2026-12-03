use crate::{
    counted::Counted,
    durable::{Fault, FaultStore},
    fixture::{self, CHAT, MESSAGES, SCHEMA},
};
use exact_collection::Engine;
use exact_collection_api::{
    Advance, ApplyReply, Batch, DeltaEdit, RecordEdit, Refusal, SourceState,
};
use exact_store_api::{Store, StoreDirectory};
use exact_store_memory::{Directories, Memory};
use std::path::Path;

type Replica = Engine<'static, FaultStore<Counted<Memory>>>;

fn open(dirs: &Directories) -> Replica {
    let store = dirs.open(Path::new("source-records"), 1).unwrap();
    Engine::new(&SCHEMA, FaultStore::new(Counted::new(store))).unwrap()
}

fn input() -> Batch {
    let mut batch = fixture::batch(
        1,
        [fixture::delta(DeltaEdit::Put(fixture::message("a", 0.0)))],
    );
    batch.state = SourceState::Advance(Advance {
        expected: vec![],
        next: vec![23],
    });
    batch
}

fn raw_key(source: u32, name: &[u8]) -> Vec<u8> {
    [b"S\x01".as_slice(), &source.to_be_bytes(), b"record/", name].concat()
}

fn check_apply(
    apply: impl FnOnce(&mut Replica, &Batch, &[RecordEdit<'_>]) -> ApplyReply,
) -> Result<(), &'static str> {
    let dirs = Directories::default();
    let mut engine = open(&dirs);
    let before = engine.store().inner().counts();
    let records = [RecordEdit::Put {
        name: b"head",
        value: b"intent",
    }];
    if !matches!(
        apply(&mut engine, &input(), &records),
        ApplyReply::Accepted(_)
    ) {
        return Err("source turn must succeed");
    }
    let after = engine.store().inner().counts();
    if after.commits - before.commits != 1 {
        return Err("source turn must commit once");
    }
    drop(engine);
    let mut engine = open(&dirs);
    let resume = engine.source_grant_for(CHAT, 0).resume().unwrap();
    if resume.head != 1 || resume.tokens != [23] {
        return Err("row batch lost its head or token");
    }
    if engine
        .lookup(MESSAGES, &fixture::key("a"))
        .unwrap()
        .is_none()
    {
        return Err("row missing after reopen");
    }
    if engine
        .store()
        .get(&raw_key(CHAT, b"head"))
        .unwrap()
        .as_deref()
        != Some(b"intent")
    {
        return Err("atomic batch omitted the source record");
    }
    Ok(())
}

#[test]
fn source_records_reopen_with_the_row_and_resume_token() {
    check_apply(|engine, batch, records| {
        engine
            .source_grant_for(CHAT, 0)
            .apply_with_records(batch, records)
    })
    .unwrap();
}

#[test]
fn seeded_source_records_omitted() {
    assert_eq!(
        check_apply(|engine, batch, _| engine.source_grant_for(CHAT, 0).apply(batch)),
        Err("atomic batch omitted the source record"),
    );
}

#[test]
fn source_records_delete_and_confine_writes_to_the_successor() {
    let dirs = Directories::default();
    let mut engine = open(&dirs);
    let delete = b"retire";
    let insert = b"new";
    assert!(matches!(
        engine.source_grant_for(CHAT, 0).apply_with_records(
            &input(),
            &[RecordEdit::Put {
                name: delete,
                value: &[1]
            }]
        ),
        ApplyReply::Accepted(_)
    ));
    let records = [
        RecordEdit::Delete { name: delete },
        RecordEdit::Put {
            name: insert,
            value: &[2],
        },
    ];
    assert_eq!(
        engine
            .source_grant_for(CHAT, 0)
            .apply_with_records(&input(), &records),
        ApplyReply::Repeated(1)
    );
    let second = fixture::batch(2, []);
    engine
        .store()
        .fault
        .set(Fault::Refuse(exact_store_api::Refusal::Full));
    assert_eq!(
        engine
            .source_grant_for(CHAT, 0)
            .apply_with_records(&second, &records),
        ApplyReply::Refused(Refusal::Full)
    );
    assert_eq!(engine.resume(CHAT).unwrap().head, 1);
    assert_eq!(
        engine.store().get(&raw_key(CHAT, delete)).unwrap(),
        Some(vec![1])
    );
    assert_eq!(engine.store().get(&raw_key(CHAT, insert)).unwrap(), None);
    assert_eq!(
        engine.store().get(&raw_key(CHAT + 1, delete)).unwrap(),
        None
    );
    assert!(matches!(
        engine
            .source_grant_for(CHAT, 0)
            .apply_with_records(&second, &records),
        ApplyReply::Accepted(_)
    ));
    assert_eq!(engine.store().get(&raw_key(CHAT, delete)).unwrap(), None);
    assert_eq!(
        engine.store().get(&raw_key(CHAT, insert)).unwrap(),
        Some(vec![2])
    );
}

fn check_work(seed_reads: bool) -> Result<(), &'static str> {
    for count in [1, 16] {
        let dirs = Directories::default();
        let mut engine = open(&dirs);
        let names: Vec<_> = (0..count).map(|n| [n]).collect();
        let records = names
            .iter()
            .map(|name| RecordEdit::Put { name, value: &[1] })
            .collect::<Vec<_>>();
        let before = engine.store().inner().counts();
        if seed_reads {
            for n in 0..count {
                engine.store().get(&raw_key(CHAT, &[n])).unwrap();
            }
        }
        assert!(matches!(
            engine
                .source_grant_for(CHAT, 0)
                .apply_with_records(&fixture::batch(1, []), &records),
            ApplyReply::Accepted(_)
        ));
        let after = engine.store().inner().counts();
        if after.seeks - before.seeks != 1 {
            return Err("an opaque record required a read");
        }
        assert_eq!(after.submitted - before.submitted, usize::from(count) + 1);
        assert_eq!(after.commits - before.commits, 1);
    }
    Ok(())
}

#[test]
fn source_records_work_is_one_write_per_record_and_no_probes() {
    check_work(false).unwrap();
}

#[test]
fn seeded_source_records_probes() {
    assert_eq!(check_work(true), Err("an opaque record required a read"));
}

#[test]
fn source_records_share_key_and_batch_limits() {
    let dirs = Directories::default();
    let mut engine = open(&dirs);
    let before = engine.store().inner().counts();
    for key in [vec![], vec![1; 1012]] {
        assert_eq!(
            engine.source_grant_for(CHAT, 0).apply_with_records(
                &input(),
                &[RecordEdit::Put {
                    name: &key,
                    value: &[1]
                }]
            ),
            ApplyReply::Refused(Refusal::WrongKey)
        );
    }
    let value = vec![0; exact_store_api::MAX_BATCH_BYTES];
    let too_large = RecordEdit::Put {
        name: b"value",
        value: &value,
    };
    assert!(matches!(
        engine
            .source_grant_for(CHAT, 0)
            .apply_with_records(&input(), &[too_large]),
        ApplyReply::Refused(Refusal::OversizeBatch(_))
    ));
    assert_eq!(engine.resume(CHAT).unwrap().head, 0);
    assert_eq!(engine.store().inner().counts().commits, before.commits);
    let name = vec![1; 1011];
    assert!(matches!(
        engine.source_grant_for(CHAT, 0).apply_with_records(
            &input(),
            &[RecordEdit::Put {
                name: &name,
                value: &[1]
            }]
        ),
        ApplyReply::Accepted(_),
    ));
    assert_eq!(
        engine.source_read_grant(CHAT, 0).record(&name),
        Ok(Some(vec![1]))
    );
}

#[test]
fn road_port_rejects_other_source_before_repeat() {
    let dirs = Directories::default();
    let mut engine = open(&dirs);
    assert_eq!(
        engine
            .source_grant_for(CHAT, 7)
            .begin_page(fixture::OTHER_MESSAGES, fixture::all()),
        Err(Refusal::WrongSource)
    );
    let mut other = fixture::batch(
        1,
        [exact_collection_api::Delta {
            collection: fixture::OTHER_MESSAGES,
            edit: DeltaEdit::Put(fixture::message("other", 0.0)),
        }],
    );
    other.source = fixture::OTHER;
    let reply = engine.source_grant_for(CHAT, 7).apply_with_records(
        &other,
        &[RecordEdit::Put {
            name: b"receipt",
            value: &[1],
        }],
    );
    assert_eq!(
        (
            reply,
            engine.resume(fixture::OTHER).unwrap().head,
            engine
                .store()
                .get(&raw_key(fixture::OTHER, b"receipt"))
                .unwrap()
        ),
        (ApplyReply::Refused(Refusal::WrongSource), 0, None),
    );
    assert_eq!(
        engine.lookup(fixture::OTHER_MESSAGES, &fixture::key("other")),
        Ok(None)
    );
    other.seq = 0;
    assert_eq!(
        engine
            .source_grant_for(CHAT, 7)
            .apply_with_local(&other, &[], &other.deltas),
        ApplyReply::Refused(Refusal::WrongSource),
    );
    assert_eq!(
        engine.source_grant_for(CHAT, 7).apply(&other),
        ApplyReply::Refused(Refusal::WrongSource),
    );
}

#[test]
fn road_port_packet_probe_prices_records() {
    use exact_collection_api::{Coverage, Mark};
    let dirs = Directories::default();
    let mut engine = open(&dirs);
    let input = fixture::batch(
        1,
        [fixture::delta(DeltaEdit::Mark(Mark {
            coverage: Coverage::Hole,
            span: fixture::all(),
        }))],
    );
    let records = [RecordEdit::Put {
        name: b"large",
        value: &[0; 4096],
    }];
    let mut grant = engine.source_grant_for(CHAT, 0);
    assert_eq!(grant.fits_packet(&input, 4096), Ok(true));
    let fits = grant.fits_packet_with_local(&input, &records, &[], 4096);
    let reply = grant.apply_with_local(&input, &records, &[]);
    assert!(
        matches!(reply, ApplyReply::Refused(Refusal::OversizeBatch(_))),
        "{reply:?}"
    );
    assert_eq!(
        fits,
        Ok(false),
        "probe missed the 4,096-byte record: {reply:?}"
    );
}

#[test]
fn road_port_ordered_records_resume_inside_source_and_prefix() {
    let dirs = Directories::default();
    let mut engine = open(&dirs);
    let put = |name| RecordEdit::Put { name, value: &[1] };
    let records = [
        put(b"x\xff\x02"),
        put(b"y"),
        put(b"x\xff"),
        put(b"x\xff\x01"),
    ];
    let mut other = fixture::batch(1, []);
    other.source = fixture::OTHER;
    assert!(matches!(
        engine
            .source_grant_for(other.source, 7)
            .apply_with_records(&other, &[put(b"x\xff\x03")]),
        ApplyReply::Accepted(_)
    ));
    assert!(matches!(
        engine
            .source_grant_for(CHAT, 7)
            .apply_with_records(&input(), &records),
        ApplyReply::Accepted(_)
    ));

    let grant = engine.source_read_grant(CHAT, 7);
    let page = |after: Option<&[u8]>, limit| {
        let mut names = Vec::new();
        grant
            .records(b"x\xff", after, limit, &mut |name, bytes| {
                assert_eq!(bytes, &[1]);
                names.push(name.to_vec());
                true
            })
            .unwrap();
        names
    };
    assert!(page(None, 0).is_empty());
    assert_eq!(page(None, 2), [b"x\xff".to_vec(), b"x\xff\x01".to_vec()]);
    assert_eq!(page(Some(b"x\xff\x01"), 2), [b"x\xff\x02".to_vec()]);
    assert_eq!(
        grant.records(b"x\xff", Some(b"y"), 1, &mut |_, _| true),
        Err(Refusal::WrongKey)
    );

    engine.store().fault.set(Fault::ReadRange);
    let grant = engine.source_read_grant(CHAT, 7);
    assert_eq!(
        grant.records(b"", None, 1, &mut |_, _| true),
        Err(Refusal::HostFailure)
    );
    assert_eq!(grant.record(b"y"), Err(Refusal::LostAuthority));
}

fn titled_message(id: &str, sent_at: f64, text: &str) -> exact_collection_api::Row {
    fixture::Message {
        id: id.into(),
        thread: "room\0".into(),
        sent_at,
        from: "sender".into(),
        text: text.into(),
    }
    .row()
}

#[derive(Clone, Copy)]
enum CommitSeed {
    None,
    LeakRow1OnFull,
}

struct SeededStore<S> {
    inner: FaultStore<Counted<S>>,
    seed: std::cell::Cell<CommitSeed>,
}

impl<S> SeededStore<S> {
    fn new(inner: S) -> Self {
        Self {
            inner: FaultStore::new(Counted::new(inner)),
            seed: std::cell::Cell::new(CommitSeed::None),
        }
    }

    fn inner(&self) -> &FaultStore<Counted<S>> {
        &self.inner
    }

    fn into_inner(self) -> S {
        self.inner.into_inner().into_inner()
    }
}

impl<S: Store> Store for SeededStore<S> {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, exact_store_api::Refusal> {
        self.inner.get(key)
    }

    fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<Vec<u8>>>, exact_store_api::Refusal> {
        self.inner.get_many(keys)
    }

    fn range(
        &self,
        range: exact_store_api::Range<'_>,
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<(), exact_store_api::Refusal> {
        self.inner.range(range, visit)
    }

    fn commit(
        &mut self,
        batch: &exact_store_api::Batch,
        durability: exact_store_api::Durability,
    ) -> Result<(), exact_store_api::Refusal> {
        use exact_collection::storage::{order_key, primary_key, PrimaryRecord};
        use exact_store_api::{Batch as StoreBatch, Operation};

        match self.seed.replace(CommitSeed::None) {
            CommitSeed::None => self.inner.commit(batch, durability),
            CommitSeed::LeakRow1OnFull => {
                let collection = SCHEMA.collection(MESSAGES).unwrap();
                let pk = primary_key(collection, &fixture::key("row-1")).unwrap();
                let old_bytes = self
                    .inner
                    .get(&pk)?
                    .expect("pre-batch row-1 primary must exist");
                let old_rec = PrimaryRecord::decode(&old_bytes, None).unwrap();
                let old_ok = order_key(collection, &old_rec.position, old_rec.generation).unwrap();
                let new_bytes = batch
                    .entries()
                    .find(|(k, _)| *k == pk.as_slice())
                    .and_then(|(_, v)| v)
                    .expect("coalesced batch must put row-1 primary");
                let new_rec = PrimaryRecord::decode(new_bytes, None).unwrap();
                let new_ok = order_key(collection, &new_rec.position, new_rec.generation).unwrap();
                let leaked = StoreBatch::new(
                    batch
                        .entries()
                        .filter(|(k, _)| {
                            *k == pk.as_slice()
                                || *k == old_ok.as_slice()
                                || *k == new_ok.as_slice()
                        })
                        .map(|(k, v)| match v {
                            Some(v) => Operation::Put(k.to_vec(), v.to_vec()),
                            None => Operation::Delete(k.to_vec()),
                        }),
                )?;
                assert_eq!(leaked.entries().count(), 3);
                self.inner.commit(&leaked, durability)?;
                Err(exact_store_api::Refusal::Full)
            }
        }
    }

    fn maintain(&mut self) -> Result<bool, exact_store_api::Refusal> {
        self.inner.maintain()
    }

    fn space(&self) -> Result<exact_store_api::Space, exact_store_api::Refusal> {
        self.inner.space()
    }
}

fn check_follower_coalescing<S: Store>(
    open_store: impl Fn() -> S,
    close_store: impl Fn(S),
    commit_seed: CommitSeed,
    submit: impl FnOnce(&mut Engine<'static, SeededStore<S>>, &Batch, &[RecordEdit<'_>]) -> ApplyReply,
    open_window: impl FnOnce(
        &mut Engine<'static, SeededStore<S>>,
        exact_collection_api::Demand,
    ) -> Result<exact_collection_api::Receipt, Refusal>,
) -> Result<(), &'static str> {
    use crate::{durable::audit_order, reference::Reference};
    use exact_collection_api::{Anchor, Changes, Coverage, Mark, Value};

    let open_engine = || Engine::new(&SCHEMA, SeededStore::new(open_store())).unwrap();
    let mut engine = open_engine();
    let mut oracle = Reference::new(&SCHEMA, 0);

    let untouched = titled_message("untouched", 0.0, "keep");
    let row_1_init = titled_message("row-1", 2.0, "initial-1");
    let row_2_init = titled_message("row-2", 1.0, "initial-2");

    let mut initial = fixture::batch(
        1,
        [
            fixture::delta(DeltaEdit::Mark(Mark {
                coverage: Coverage::Loaded,
                span: fixture::all(),
            })),
            fixture::delta(DeltaEdit::Put(untouched.clone())),
            fixture::delta(DeltaEdit::Put(row_1_init.clone())),
            fixture::delta(DeltaEdit::Put(row_2_init.clone())),
        ],
    );
    initial.state = SourceState::Advance(Advance {
        expected: vec![],
        next: b"cur-1".to_vec(),
    });
    let initial_cursor = [RecordEdit::Put {
        name: b"sync",
        value: b"cur-1",
    }];
    if !matches!(
        engine
            .source_grant_for(CHAT, 0)
            .apply_with_records(&initial, &initial_cursor),
        ApplyReply::Accepted(_)
    ) {
        return Err("initial follower setup batch failed");
    }
    if !matches!(oracle.apply(initial), ApplyReply::Accepted(_)) {
        return Err("oracle rejected initial follower setup batch");
    }

    let row_2_reborn = titled_message("row-2", 4.0, "reborn");
    let row_1_mid = titled_message("row-1", 3.0, "mid");
    let row_1_final = titled_message("row-1", 1.5, "final");
    let ephemeral = titled_message("ephemeral", 0.5, "gone");

    let mut coalesced = fixture::batch(
        2,
        [
            // Delete-then-reinsert an existing row at a new order position.
            fixture::delta(DeltaEdit::Remove(fixture::key("row-2"))),
            fixture::delta(DeltaEdit::Put(row_2_reborn.clone())),
            // Repeated upserts to the same key; event order must keep the last write.
            fixture::delta(DeltaEdit::Put(row_1_mid)),
            fixture::delta(DeltaEdit::Put(row_1_final.clone())),
            // Insert-then-delete of a new ephemeral row in the same batch.
            fixture::delta(DeltaEdit::Put(ephemeral)),
            fixture::delta(DeltaEdit::Remove(fixture::key("ephemeral"))),
        ],
    );
    coalesced.state = SourceState::Advance(Advance {
        expected: b"cur-1".to_vec(),
        next: b"cur-2".to_vec(),
    });
    let next_cursor = [RecordEdit::Put {
        name: b"sync",
        value: b"cur-2",
    }];

    let mut demand = fixture::demand(Anchor::Start);
    demand.after = 10;

    // A refused commit must leave every affected row, its order, token, and follower cursor
    // untouched.
    if matches!(commit_seed, CommitSeed::LeakRow1OnFull) {
        engine.store().seed.set(CommitSeed::LeakRow1OnFull);
    } else {
        engine
            .store()
            .inner()
            .fault
            .set(Fault::Refuse(exact_store_api::Refusal::Full));
    }
    if engine
        .source_grant_for(CHAT, 0)
        .apply_with_records(&coalesced, &next_cursor)
        != ApplyReply::Refused(Refusal::Full)
    {
        return Err("faulted follower commit was not refused");
    }
    let resume_after_refusal = engine
        .resume(CHAT)
        .map_err(|_| "resume failed after refusal")?;
    let pre_expected = oracle
        .window(&demand, [false; 2])
        .map_err(|_| "oracle pre-batch window failed")?;
    let pre_receipt = engine
        .open(demand.clone())
        .map_err(|_| "window open failed after refusal")?;
    let pre_lease = pre_receipt.lease;
    let Changes::Reset(pre_rows) = pre_receipt.changes else {
        return Err("pre-batch window receipt must be a reset");
    };
    engine
        .close(pre_lease)
        .map_err(|_| "window close failed after refusal")?;
    if resume_after_refusal.head != 1
        || resume_after_refusal.tokens != b"cur-1"
        || engine
            .source_read_grant(CHAT, 0)
            .record(b"sync")
            .map_err(|_| "cursor read failed after refusal")?
            .as_deref()
            != Some(b"cur-1".as_slice())
        || engine
            .lookup(MESSAGES, &fixture::key("untouched"))
            .map_err(|_| "lookup untouched failed after refusal")?
            != Some(untouched.clone())
        || engine
            .lookup(MESSAGES, &fixture::key("row-1"))
            .map_err(|_| "lookup row-1 failed after refusal")?
            != Some(row_1_init)
        || engine
            .lookup(MESSAGES, &fixture::key("row-2"))
            .map_err(|_| "lookup row-2 failed after refusal")?
            != Some(row_2_init)
        || engine
            .lookup(MESSAGES, &fixture::key("ephemeral"))
            .map_err(|_| "lookup ephemeral failed after refusal")?
            .is_some()
        || pre_rows != pre_expected.rows
    {
        return Err("refused follower batch mutated persisted state");
    }
    audit_order(&SCHEMA, engine.store())?;

    let before = engine.store().inner().inner().counts();
    if !matches!(
        submit(&mut engine, &coalesced, &next_cursor),
        ApplyReply::Accepted(_)
    ) {
        return Err("coalesced follower batch was not accepted");
    }
    let after = engine.store().inner().inner().counts();
    if after.commits - before.commits != 1 {
        return Err("follower batch must commit rows and cursor in one store commit");
    }
    if !matches!(oracle.apply(coalesced), ApplyReply::Accepted(_)) {
        return Err("oracle rejected coalesced follower batch");
    }
    audit_order(&SCHEMA, engine.store())?;

    close_store(engine.into_store().into_inner());
    let mut reopened = open_engine();
    let resume = reopened
        .source_grant_for(CHAT, 0)
        .resume()
        .map_err(|_| "resume failed after reopen")?;
    if resume.head != 2 || resume.tokens != b"cur-2" {
        return Err("follower resume head or token lost after reopen");
    }
    if reopened
        .source_read_grant(CHAT, 0)
        .record(b"sync")
        .map_err(|_| "cursor read failed after reopen")?
        .as_deref()
        != Some(b"cur-2".as_slice())
    {
        return Err("follower cursor missing after reopen");
    }
    if reopened
        .lookup(MESSAGES, &fixture::key("row-2"))
        .map_err(|_| "lookup row-2 failed")?
        != Some(row_2_reborn)
    {
        return Err("delete-then-reinsert row missing or wrong");
    }
    if reopened
        .lookup(MESSAGES, &fixture::key("row-1"))
        .map_err(|_| "lookup row-1 failed")?
        != Some(row_1_final)
    {
        return Err("repeated upsert kept stale row");
    }
    if reopened
        .lookup(MESSAGES, &fixture::key("ephemeral"))
        .map_err(|_| "lookup ephemeral failed")?
        .is_some()
    {
        return Err("insert-then-delete ephemeral row survived");
    }
    if reopened
        .lookup(MESSAGES, &fixture::key("untouched"))
        .map_err(|_| "lookup untouched failed")?
        != Some(untouched)
    {
        return Err("untouched row was lost");
    }

    let receipt = open_window(&mut reopened, demand.clone())
        .map_err(|_| "window open failed after reopen")?;
    let expected = oracle
        .window(&demand, [false; 2])
        .map_err(|_| "oracle window failed")?;
    let Changes::Reset(rows) = receipt.changes else {
        return Err("initial window receipt must be a reset");
    };
    if rows != expected.rows {
        return Err("reopened ordered window disagrees with reference");
    }
    let ids: Vec<&str> = rows
        .iter()
        .map(|presented| match &presented.row.fields[0] {
            Value::Text(id) => id.as_str(),
            _ => "",
        })
        .collect();
    if ids != ["untouched", "row-1", "row-2"] {
        return Err("reopened window order is wrong");
    }
    close_store(reopened.into_store().into_inner());
    Ok(())
}

pub(crate) fn check_follower_coalescing_store<S: Store>(
    open_store: impl Fn() -> S,
    close_store: impl Fn(S),
) -> Result<(), &'static str> {
    check_follower_coalescing(
        open_store,
        close_store,
        CommitSeed::None,
        |engine, batch, records| {
            engine
                .source_grant_for(CHAT, 0)
                .apply_with_records(batch, records)
        },
        |engine, demand| engine.open(demand),
    )
}

#[test]
fn follower_batch_coalesces_ordered_deltas_and_cursor_atomically_across_reopen() {
    let dirs = Directories::default();
    let path = Path::new("follower-coalescing");
    check_follower_coalescing_store(
        || dirs.open(path, 1).unwrap(),
        |store| dirs.close(store).unwrap(),
    )
    .unwrap();
}

#[test]
fn seeded_refused_follower_batch_leaking_row_1_is_refused() {
    let dirs = Directories::default();
    let path = Path::new("seed-refused-leak-row-1");
    let err = check_follower_coalescing(
        || dirs.open(path, 1).unwrap(),
        |store| dirs.close(store).unwrap(),
        CommitSeed::LeakRow1OnFull,
        |engine, batch, records| {
            engine
                .source_grant_for(CHAT, 0)
                .apply_with_records(batch, records)
        },
        |engine, demand| engine.open(demand),
    )
    .unwrap_err();
    assert_eq!(err, "refused follower batch mutated persisted state");
}

#[test]
fn seeded_follower_coalescing_stale_position_is_refused() {
    use exact_collection_api::Changes;

    let dirs = Directories::default();
    let path = Path::new("seed-stale-row-1-position");
    let err = check_follower_coalescing(
        || dirs.open(path, 1).unwrap(),
        |store| dirs.close(store).unwrap(),
        CommitSeed::None,
        |engine, batch, records| {
            engine
                .source_grant_for(CHAT, 0)
                .apply_with_records(batch, records)
        },
        |engine, demand| {
            let mut receipt = engine.open(demand)?;
            let Changes::Reset(rows) = &mut receipt.changes else {
                panic!("expected reset receipt");
            };
            let row_1 = rows
                .iter_mut()
                .find(|presented| presented.at.identity.key == fixture::key("row-1"))
                .expect("row-1 must be present in reopened window");
            row_1.at.position = SCHEMA
                .collection(MESSAGES)
                .unwrap()
                .position(&titled_message("row-1", 3.0, "mid"))
                .unwrap();
            Ok(receipt)
        },
    )
    .unwrap_err();
    assert_eq!(err, "reopened ordered window disagrees with reference");
}

#[test]
fn seeded_follower_coalescing_removes_after_puts_breaks_delete_then_reinsert() {
    let dirs = Directories::default();
    let path = Path::new("seed-removes-after-puts");
    let err = check_follower_coalescing(
        || dirs.open(path, 1).unwrap(),
        |store| dirs.close(store).unwrap(),
        CommitSeed::None,
        |engine, batch, records| {
            let mut mutated = batch.clone();
            mutated
                .deltas
                .sort_by_key(|d| matches!(d.edit, DeltaEdit::Remove(_)));
            engine
                .source_grant_for(CHAT, 0)
                .apply_with_records(&mutated, records)
        },
        |engine, demand| engine.open(demand),
    )
    .unwrap_err();
    assert_eq!(err, "delete-then-reinsert row missing or wrong");
}

#[test]
fn seeded_follower_coalescing_puts_after_removes_breaks_insert_then_delete() {
    let dirs = Directories::default();
    let path = Path::new("seed-puts-after-removes");
    let err = check_follower_coalescing(
        || dirs.open(path, 1).unwrap(),
        |store| dirs.close(store).unwrap(),
        CommitSeed::None,
        |engine, batch, records| {
            let mut mutated = batch.clone();
            mutated
                .deltas
                .sort_by_key(|d| matches!(d.edit, DeltaEdit::Put(_)));
            engine
                .source_grant_for(CHAT, 0)
                .apply_with_records(&mutated, records)
        },
        |engine, demand| engine.open(demand),
    )
    .unwrap_err();
    assert_eq!(err, "insert-then-delete ephemeral row survived");
}

#[test]
fn seeded_follower_coalescing_keeps_first_put_breaks_event_order() {
    let dirs = Directories::default();
    let path = Path::new("seed-first-put-wins");
    let err = check_follower_coalescing(
        || dirs.open(path, 1).unwrap(),
        |store| dirs.close(store).unwrap(),
        CommitSeed::None,
        |engine, batch, records| {
            let mut mutated = batch.clone();
            let mut seen = std::collections::BTreeSet::new();
            mutated.deltas.retain(|d| match &d.edit {
                DeltaEdit::Put(row) => {
                    let key = row.fields[0].clone();
                    seen.insert(format!("{key:?}"))
                }
                _ => true,
            });
            engine
                .source_grant_for(CHAT, 0)
                .apply_with_records(&mutated, records)
        },
        |engine, demand| engine.open(demand),
    )
    .unwrap_err();
    assert_eq!(err, "repeated upsert kept stale row");
}

#[test]
fn seeded_follower_batch_splits_cursor_from_rows_fails_atomicity() {
    let dirs = Directories::default();
    let path = Path::new("seed-split-cursor");
    let err = check_follower_coalescing(
        || dirs.open(path, 1).unwrap(),
        |store| dirs.close(store).unwrap(),
        CommitSeed::None,
        |engine, batch, records| {
            let mut rows_only = batch.clone();
            rows_only.state = SourceState::Keep;
            let _ = engine.source_grant_for(CHAT, 0).apply(&rows_only);
            let mut cursor_only = fixture::batch(batch.seq + 1, []);
            cursor_only.state = batch.state.clone();
            engine
                .source_grant_for(CHAT, 0)
                .apply_with_records(&cursor_only, records)
        },
        |engine, demand| engine.open(demand),
    )
    .unwrap_err();
    assert_eq!(
        err,
        "follower batch must commit rows and cursor in one store commit"
    );
}

#[test]
fn seeded_follower_batch_omits_cursor_record() {
    let dirs = Directories::default();
    let path = Path::new("seed-omit-cursor");
    let err = check_follower_coalescing(
        || dirs.open(path, 1).unwrap(),
        |store| dirs.close(store).unwrap(),
        CommitSeed::None,
        |engine, batch, _| engine.source_grant_for(CHAT, 0).apply(batch),
        |engine, demand| engine.open(demand),
    )
    .unwrap_err();
    assert_eq!(err, "follower cursor missing after reopen");
}
