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
