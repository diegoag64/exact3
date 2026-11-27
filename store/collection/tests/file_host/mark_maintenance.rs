use crate::{
    counted::Counted,
    durable::{Fault, FaultStore},
    fixture::*,
    maintenance::{accepted, fill, hole, refusal_fixture, refuse_then_reprepare, replace, row},
};
use exact_collection::Engine;
use exact_collection_api::{DeltaEdit, Refusal};
use exact_store_api::{
    Batch, Durability, Operation, Refusal as StoreRefusal, Store, StoreDirectory,
};
use file_host::{Handle, Io, NativeDirectory};
use std::time::Instant;

fn mark(n: u32, fault: Fault) -> (Io, u64) {
    let root = tempfile::tempdir().unwrap();
    let directory = NativeDirectory::new(1, Default::default());
    let store = directory.create(root.path(), 1, 1).unwrap();
    let mut engine = Engine::new(&SCHEMA, store).unwrap();
    let seq = fill(&mut engine, n);
    let mut store = engine.into_store();
    store.commit(&Batch::default(), Durability::Strict).unwrap();
    while store.maintain().unwrap() {}
    let mut engine = Engine::new(&SCHEMA, FaultStore::new(store)).unwrap();
    let page = replace(&mut engine, seq, n / 2);
    engine.store().inner().take_io();
    let start = Instant::now();
    assert_eq!(accepted(engine.source_grant(1).apply(&page)).edited, 1_000);
    let page_io = engine.store().inner().take_io();
    println!(
        "{n} rows, native page in {:?}: {page_io:?}",
        start.elapsed()
    );
    assert_eq!(page_io.maintenance_slices, 0);

    let seed = matches!(fault, Fault::DrainBeforeCommit);
    engine.store().fault.set(fault);
    let layout_bytes = |store: &Handle| store.layout_counts().written.iter().sum::<u64>();
    let before = layout_bytes(engine.store().inner());
    let start = Instant::now();
    accepted(engine.source_grant(0).apply(&hole(seq + 1, n * 4 / 5)));
    let io = engine.store().inner().take_io();
    let maintenance_bytes = layout_bytes(engine.store().inner()) - before;
    println!(
        "{n} rows, native mark in {:?}: {io:?}, {maintenance_bytes} layout bytes",
        start.elapsed()
    );
    assert!(engine
        .lookup(MESSAGES, &key(&format!("{:08}", n * 4 / 5)))
        .unwrap()
        .is_none());
    directory.close(engine.into_store().into_inner()).unwrap();
    if !seed {
        let store = directory.open(root.path(), 1).unwrap();
        let mut engine = Engine::new(&SCHEMA, store).unwrap();
        if one_slice(&mut engine, Engine::maintain).unwrap() {
            to_idle(&mut engine);
        } else {
            assert!(!engine.maintain().unwrap());
            assert_eq!(engine.store().take_io().maintenance_slices, 0);
        }
        directory.close(engine.into_store()).unwrap();
    }
    (io, maintenance_bytes)
}

fn mark_bound((io, maintenance_bytes): (Io, u64)) -> Result<(), &'static str> {
    if io.write_bytes > 4_804
        || io.sync_calls > 1
        || io.directory_syncs != 0
        || io.maintenance_slices != 0
        || maintenance_bytes != 0
    {
        return Err("hole mark paid for more than its own commit");
    }
    Ok(())
}

#[test]
#[ignore = "512,000 retained rows on the real native host"]
fn hole_mark_after_page() {
    for n in [512_000, 64_000] {
        mark_bound(mark(n, Fault::None)).unwrap();
        let refusal = mark_bound(mark(n, Fault::DrainBeforeCommit)).unwrap_err();
        assert_eq!(refusal, "hole mark paid for more than its own commit");
        println!("drain before commit: {refusal}");
    }
}

fn owes_a_freeze() -> (tempfile::TempDir, NativeDirectory, Engine<'static, Handle>) {
    let root = tempfile::tempdir().unwrap();
    let directory = NativeDirectory::new(
        1,
        exact_store_web::Options {
            freeze_entries: 1,
            ..Default::default()
        },
    );
    let store = directory.create(root.path(), 1, 1).unwrap();
    let mut engine = Engine::new(&SCHEMA, store).unwrap();
    accepted(
        engine
            .source_grant(0)
            .apply(&batch(1, [delta(DeltaEdit::Put(row(0)))])),
    );
    (root, directory, engine)
}

fn one_slice(
    engine: &mut Engine<'static, Handle>,
    run: impl FnOnce(&mut Engine<'static, Handle>) -> Result<bool, Refusal>,
) -> Result<bool, &'static str> {
    engine.store().take_io();
    let started = Instant::now();
    let more = run(engine).unwrap();
    let io = engine.store().take_io();
    println!(
        "native maintenance in {:?}, more={more}: {io:?}",
        started.elapsed()
    );
    match io.maintenance_slices {
        0 => Err("opened engine skipped its first store slice"),
        1 => Ok(more),
        _ => Err("one engine maintenance call ran multiple store slices"),
    }
}

fn to_idle(engine: &mut Engine<'static, Handle>) {
    let mut more = true;
    for _ in 0..32 {
        more = one_slice(engine, Engine::maintain).unwrap();
        if !more {
            break;
        }
    }
    assert!(!more, "native work did not reach idle");
    assert!(!engine.maintain().unwrap());
    assert_eq!(engine.store().take_io().maintenance_slices, 0);
}

#[test]
fn maintenance_runs_one_slice() {
    let (_root, _, mut engine) = owes_a_freeze();
    assert!(one_slice(&mut engine, Engine::maintain).unwrap());
    to_idle(&mut engine);
    let (_root, _, mut engine) = owes_a_freeze();
    let refusal = one_slice(&mut engine, |engine| {
        while engine.maintain()? {}
        Ok(false)
    })
    .unwrap_err();
    assert_eq!(
        refusal,
        "one engine maintenance call ran multiple store slices"
    );
    println!("drain in one call: {refusal}");
}

#[test]
fn opening_with_work_owes_a_slice() {
    let (root, directory, engine) = owes_a_freeze();
    directory.close(engine.into_store()).unwrap();
    let store = directory.open(root.path(), 1).unwrap();
    let mut engine = Engine::new(&SCHEMA, store).unwrap();
    assert_eq!(
        engine.lookup(MESSAGES, &key("00000000")).unwrap(),
        Some(row(0))
    );
    let refusal = one_slice(&mut engine, |_| Ok(false)).unwrap_err();
    assert_eq!(refusal, "opened engine skipped its first store slice");
    println!("open marked idle: {refusal}");
    assert!(one_slice(&mut engine, Engine::maintain).unwrap());
    to_idle(&mut engine);
}

#[test]
fn native_mark_refusal_keeps_ticket_job_and_view() {
    for (expected, fault) in [
        (Refusal::Busy, Fault::None),
        (Refusal::Full, Fault::Refuse(StoreRefusal::Full)),
    ] {
        let root = tempfile::tempdir().unwrap();
        let directory = NativeDirectory::new(
            1,
            exact_store_web::Options {
                freeze_entries: 1,
                replay_entries: 64,
                ..Default::default()
            },
        );
        let mut engine =
            Engine::new(&SCHEMA, directory.create(root.path(), 1, 1).unwrap()).unwrap();
        refusal_fixture(&mut engine);
        while engine.maintain().unwrap() {}
        let mut store = engine.into_store();
        if expected == Refusal::Busy {
            for index in 0..64u8 {
                let edit = Batch::new([Operation::Put(vec![b'p', index], vec![0])]).unwrap();
                store.commit(&edit, Durability::Strict).unwrap();
            }
        }
        let engine = Engine::new(&SCHEMA, FaultStore::new(Counted::new(store))).unwrap();
        directory
            .close(refuse_then_reprepare(engine, expected, fault))
            .unwrap();
    }
}
