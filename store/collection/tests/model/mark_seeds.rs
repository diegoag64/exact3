use crate::{
    counted::Counted,
    durable::{audit_order, Fault, FaultStore},
    fixture::*,
    marks::{cut, mark, put},
};
use exact_collection::{storage::collection_prefix, Engine};
use exact_collection_api::*;
use exact_store_api::{Bound, Range, Store, StoreDirectory};
use exact_store_memory::{Directories, Memory};
use std::path::Path;

fn accepted(reply: ApplyReply) {
    assert!(matches!(reply, ApplyReply::Accepted(_)), "{reply:?}");
}

fn setup(map: &Directories) -> Engine<'static, FaultStore<Memory>> {
    let store = map.open(Path::new("marks-seeds"), 1).unwrap();
    Engine::new(&SCHEMA, FaultStore::new(store)).unwrap()
}

fn jobs(store: &impl Store) -> Vec<u64> {
    let mut lo = collection_prefix(MESSAGES).to_vec();
    lo.push(4);
    let mut hi = lo.clone();
    hi[6] = 5;
    let mut jobs = Vec::new();
    store
        .range(
            Range {
                lo: Bound::Included(&lo),
                hi: Bound::Excluded(&hi),
                limit: usize::MAX,
                reverse: false,
            },
            &mut |key, _| {
                jobs.push(u64::from_be_bytes(key[lo.len()..].try_into().unwrap()));
                true
            },
        )
        .unwrap();
    jobs
}

fn distinguish_generations(fault: Fault) -> Result<(), &'static str> {
    let map = Directories::default();
    let mut engine = setup(&map);
    accepted(
        engine
            .source_grant(0)
            .apply(&batch(1, [put("a", 1.0), put("b", 2.0)])),
    );
    engine.store().fault.set(fault);
    accepted(engine.source_grant(0).apply(&batch(
        2,
        [
            mark(Cut::Low, cut("b", 2.0), Coverage::Hole),
            mark(cut("a", 1.0), Cut::High, Coverage::Hole),
        ],
    )));
    if jobs(engine.store()) != [1, 2] {
        return Err("overlapping holes reused one generation");
    }
    Ok(())
}

fn policy_does_not_advance(fault: Fault) -> Result<(), &'static str> {
    let map = Directories::default();
    let mut engine = setup(&map);
    accepted(engine.source_grant(0).apply(&batch(1, [put("a", 1.0)])));
    engine.store().fault.set(fault);
    engine.mark_hole(MESSAGES, &all()).unwrap();
    if engine.resume(CHAT).unwrap().head != 1 {
        return Err("policy hole consumed the source successor");
    }
    accepted(engine.source_grant(0).apply(&batch(2, [put("a", 1.0)])));
    assert_eq!(
        engine.lookup(MESSAGES, &key("a")).unwrap(),
        Some(message("a", 1.0))
    );
    Ok(())
}

#[test]
fn seeded_source_number_cannot_serve_as_a_generation() {
    distinguish_generations(Fault::None).unwrap();
    policy_does_not_advance(Fault::None).unwrap();
    for refusal in [
        distinguish_generations(Fault::SameMarkGeneration).unwrap_err(),
        policy_does_not_advance(Fault::ConsumePolicySuccessor).unwrap_err(),
    ] {
        println!("{refusal}");
    }
}

fn interior_cut(fault: Fault) -> Result<(), &'static str> {
    let map = Directories::default();
    let mut engine = setup(&map);
    let interior = cut("b", 2.0);
    accepted(engine.source_grant(0).apply(&batch(
        1,
        [mark(interior.clone(), Cut::High, Coverage::Loaded)],
    )));
    accepted(
        engine
            .source_grant(0)
            .apply(&batch(2, [mark(Cut::Low, Cut::High, Coverage::Hole)])),
    );
    engine.store().fault.set(fault);
    accepted(
        engine
            .source_grant(0)
            .apply(&batch(3, [mark(Cut::Low, Cut::High, Coverage::Loaded)])),
    );
    if engine
        .coverage(MESSAGES, &all().prefix, &interior, false)
        .unwrap()
        != Coverage::Loaded
    {
        return Err("old interior predecessor shadowed the refill");
    }
    while engine.reclaim().unwrap() {}
    assert_eq!(
        engine
            .coverage(MESSAGES, &all().prefix, &interior, false)
            .unwrap(),
        Coverage::Loaded
    );
    Ok(())
}

#[test]
fn seeded_loaded_mark_omits_an_interior_cut() {
    interior_cut(Fault::None).unwrap();
    let refusal = interior_cut(Fault::SkipInteriorCut).unwrap_err();
    assert_eq!(refusal, "old interior predecessor shadowed the refill");
    println!("{refusal}");
}

fn detached_pair(fault: Fault) -> (Result<(), &'static str>, Result<(), &'static str>) {
    let map = Directories::default();
    let mut engine = setup(&map);
    accepted(engine.source_grant(0).apply(&batch(1, [put("a", 1.0)])));
    accepted(
        engine
            .source_grant(0)
            .apply(&batch(2, [mark(Cut::Low, Cut::High, Coverage::Hole)])),
    );
    engine.store().fault.set(fault);
    accepted(engine.source_grant(0).apply(&batch(3, [put("a", 3.0)])));
    let both_families = audit_order(&SCHEMA, engine.store());
    while engine.reclaim().unwrap() {}
    let preserved = (engine.lookup(MESSAGES, &key("a")).unwrap() == Some(message("a", 3.0)))
        .then_some(())
        .ok_or("drain deleted the new body");
    (both_families, preserved)
}

#[test]
fn seeded_hidden_reinsert_forgets_the_detached_order() {
    assert_eq!(detached_pair(Fault::None), (Ok(()), Ok(())));
    let (audit, lookup) = detached_pair(Fault::LeaveOrder);
    assert_eq!(audit, Err("order entry has no naming primary record"));
    assert_eq!(lookup, Err("drain deleted the new body"));
    println!("{}, {}", audit.unwrap_err(), lookup.unwrap_err());
}

#[test]
fn light_packet_accepts_4096_and_refuses_4097_as_a_whole() {
    let map = Directories::default();
    let store = Counted::new(map.open(Path::new("light"), 1).unwrap());
    let mut engine = Engine::new(&SCHEMA, store).unwrap();
    let mut input = batch(
        1,
        [mark(
            cut(&"a".repeat(851), 1.0),
            cut(&"b".repeat(851), 2.0),
            Coverage::Hole,
        )],
    );
    let state = |len| {
        SourceState::Advance(Advance {
            expected: vec![],
            next: vec![0; len],
        })
    };
    input.state = state(1000);
    let ApplyReply::Refused(Refusal::OversizeBatch(Size {
        limit: 4096,
        actual,
    })) = engine.source_grant(0).apply(&input)
    else {
        panic!("oversize hole with tokens must report its size");
    };
    let fixed = actual as usize - 1000;
    assert_eq!(engine.store().take().commits, 0);
    input.state = state(4097 - fixed);
    assert_eq!(engine.source_grant(0).fits_packet(&input, 4096), Ok(false));
    assert_eq!(
        engine.source_grant(0).apply(&input),
        ApplyReply::Refused(Refusal::OversizeBatch(Size {
            limit: 4096,
            actual: 4097
        }))
    );
    assert_eq!(engine.store().take().commits, 0);
    assert!(jobs(engine.store()).is_empty());
    assert_eq!(engine.resume(CHAT).unwrap().head, 0);
    input.state = state(4096 - fixed);
    assert_eq!(engine.source_grant(0).fits_packet(&input, 4095), Ok(false));
    assert_eq!(engine.source_grant(0).fits_packet(&input, 4096), Ok(true));
    engine.store().take();
    accepted(engine.source_grant(0).apply(&input));
    let work = engine.store().take();
    assert_eq!(
        (
            work.commits,
            work.submitted,
            work.submitted_bytes + 2 * work.submitted + 4
        ),
        (1, 6, 4096)
    );
    assert_eq!(jobs(engine.store()), [1]);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn unknown_mark_reply_requires_reopen_and_recovers_the_whole_mark() {
    use exact_store_sqlite::SqliteDirectory;
    for installed in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let open = || {
            Engine::new(
                &SCHEMA,
                FaultStore::new(SqliteDirectory::open_exclusive(directory.path(), 1).unwrap()),
            )
            .unwrap()
        };
        let mut engine = open();
        let middle = cut("b", 2.0);
        accepted(engine.source_grant(0).apply(&batch(
            1,
            [put("b", 2.0), mark(middle, Cut::High, Coverage::Loaded)],
        )));
        engine.store().fault.set(Fault::Unknown(installed));
        let mark = batch(2, [mark(Cut::Low, Cut::High, Coverage::Hole)]);
        assert_eq!(
            engine.source_grant(0).apply(&mark),
            ApplyReply::Refused(Refusal::HostFailure)
        );
        assert_eq!(
            engine.lookup(MESSAGES, &key("b")),
            Err(Refusal::LostAuthority)
        );
        SqliteDirectory
            .close(engine.into_store().into_inner())
            .unwrap();
        let engine = open();
        assert_eq!(
            engine.lookup(MESSAGES, &key("b")).unwrap(),
            (!installed).then(|| message("b", 2.0))
        );
        assert_eq!(
            engine.resume(CHAT).unwrap().head,
            if installed { 2 } else { 1 }
        );
        assert_eq!(
            jobs(engine.store()),
            if installed { vec![1] } else { vec![] }
        );
    }
}

#[test]
fn superseded_cut_versions_retire_but_right_hand_state_survives() {
    let map = Directories::default();
    let mut engine = setup(&map);
    let middle = cut("b", 2.0);
    let contents = || [put("a", 1.0), put("c", 3.0)];
    accepted(
        engine.source_grant(0).apply(&batch(
            1,
            contents()
                .into_iter()
                .chain([mark(Cut::Low, Cut::High, Coverage::Loaded)]),
        )),
    );
    for seq in [2, 3] {
        accepted(engine.source_grant(0).apply(&batch(
            seq,
            [mark(Cut::Low, middle.clone(), Coverage::Hole)],
        )));
    }
    while engine.reclaim().unwrap() {}
    assert_eq!(
        engine.lookup(MESSAGES, &key("c")).unwrap(),
        Some(message("c", 3.0))
    );
    assert_eq!(
        engine
            .coverage(MESSAGES, &all().prefix, &middle, false)
            .unwrap(),
        Coverage::Loaded
    );
    let count = |engine: &Engine<'_, FaultStore<Memory>>| {
        let lo = [collection_prefix(MESSAGES).as_slice(), &[3]].concat();
        let hi = [collection_prefix(MESSAGES).as_slice(), &[4]].concat();
        let mut cuts = 0;
        engine
            .store()
            .range(
                Range {
                    lo: Bound::Included(&lo),
                    hi: Bound::Excluded(&hi),
                    limit: usize::MAX,
                    reverse: false,
                },
                &mut |_, _| {
                    cuts += 1;
                    true
                },
            )
            .unwrap();
        cuts
    };
    assert_eq!(count(&engine), 3, "superseded high version survives drain");
    accepted(
        engine
            .source_grant(0)
            .apply(&batch(4, [mark(Cut::Low, Cut::High, Coverage::Loaded)])),
    );
    assert_eq!(
        count(&engine),
        3,
        "loaded mark retained an unneeded old version"
    );
}

#[test]
fn exhausted_generation_requires_refilling_into_a_new_collection() {
    use exact_store_api::{Batch as WriteBatch, Durability as Flush, Operation, Store};
    let map = Directories::default();
    let mut store = map.open(Path::new("generation exhaustion"), 1).unwrap();
    let mut counter = exact_collection::storage::collection_prefix(MESSAGES).to_vec();
    counter.push(5);
    let head = exact_collection::storage::head_key(CHAT);
    store
        .commit(
            &WriteBatch::new(
                [counter, head].map(|key| Operation::Put(key, u64::MAX.to_be_bytes().into())),
            )
            .unwrap(),
            Flush::Strict,
        )
        .unwrap();
    let mut engine = Engine::new(&SCHEMA, store).unwrap();
    let error = engine.mark_hole(MESSAGES, &all()).unwrap_err();
    assert_eq!(
        error.remedy(),
        "refill the replica into a new collection id"
    );
    assert_eq!(engine.resume(CHAT).unwrap().head, u64::MAX);
    assert_eq!(
        engine.source_grant(0).apply(&batch(u64::MAX, [])),
        ApplyReply::Repeated(u64::MAX)
    );
}
