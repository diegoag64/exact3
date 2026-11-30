use super::{probe::*, *};
use exact_store_api::Durability;

fn creation(seed: Seed, stop: Option<(usize, Stop)>) -> Result<Vec<Call>, String> {
    let dirs = Directories::default();
    let mut engine =
        Engine::new_origin(&SCHEMA, Probe::new(store(&dirs), seed), APP, NAME).unwrap();
    if let Some((index, phase)) = stop {
        engine.store().stop_at(index, phase);
    }
    let opened = OriginPort::open(&mut engine, APP, NAME);
    let calls = engine.into_store().calls.into_inner();
    let reopened = store(&dirs);
    let catalog = reopened.get(CATALOG).unwrap().is_some();
    let head = reopened.get(&head_key(ID)).unwrap().is_some();
    if catalog != head {
        return Err("creation left the catalog and head in separate batches".into());
    }
    if opened.is_ok() && !catalog {
        return Err("open returned before strict creation committed".into());
    }
    if let Some((index, phase)) = stop {
        assert!(opened.is_err());
        assert_eq!(catalog, index == 2 && phase == Stop::After);
    }
    let mut engine = Engine::new_origin(&SCHEMA, reopened, APP, NAME).unwrap();
    assert_eq!(
        OriginPort::open(&mut engine, APP, NAME),
        Ok(OriginHead::default())
    );
    assert!(engine.read(&Cut::Low, false, 1).unwrap().rows.is_empty());
    Ok(calls)
}

fn edit(seed: Seed, stop: Option<(usize, Stop)>) -> Result<Vec<Call>, String> {
    let dirs = Directories::default();
    let mut initial = Engine::new_origin(&SCHEMA, store(&dirs), APP, NAME).unwrap();
    let zero = OriginPort::open(&mut initial, APP, NAME).unwrap();
    let mut expected = OriginInterim::admit(&SCHEMA, APP, NAME).unwrap();
    expected.open(APP, NAME).unwrap();
    let setup = input(
        1,
        zero,
        vec![Write::Add(row("c", "old")), Write::Add(row("d", "old"))],
    );
    assert_eq!(initial.edit(setup.clone()), expected.edit(setup));
    drop(initial);
    let old = expected.head().unwrap();
    let old_views = views(&expected);
    let mut engine =
        Engine::new_origin(&SCHEMA, Probe::new(store(&dirs), seed), APP, NAME).unwrap();
    assert_eq!(OriginPort::open(&mut engine, APP, NAME), Ok(old));
    if let Some((index, phase)) = stop {
        engine.store().stop_at(index, phase);
    } else {
        engine.store().calls.borrow_mut().clear();
    }
    let input = input(
        2,
        old,
        vec![
            Write::Put(row("c", "changed")),
            Write::Remove(key("d")),
            Write::Add(row("b", "new")),
        ],
    );
    let committed = expected.edit(input.clone());
    let delivery = engine.edit(input);
    let calls = engine.into_store().calls.into_inner();
    let mut engine = Engine::new_origin(&SCHEMA, store(&dirs), APP, NAME).unwrap();
    let recovered = OriginPort::open(&mut engine, APP, NAME).unwrap();
    let new = expected.head().unwrap();
    if recovered != old && recovered != new {
        return Err(format!("unexpected head after cut: {recovered:?}"));
    }
    let recovered_views = views(&engine);
    if (recovered == old && recovered_views != old_views)
        || (recovered == new && recovered_views != views(&expected))
    {
        return Err("the reopened run differs from the state at its head".into());
    }
    if delivery == committed && recovered != new {
        return Err("a returned strict commit was lost".into());
    }
    match stop {
        Some((2, phase)) => {
            assert!(matches!(delivery, EditDelivery::Reconcile { .. }));
            assert_eq!(recovered, if phase == Stop::After { new } else { old });
        }
        Some(_) => {
            assert!(matches!(
                delivery,
                EditDelivery::Answer(EditReply::Refused { .. })
            ));
            assert_eq!(recovered, old);
        }
        None if matches!(seed, Seed::None) => assert_eq!(delivery, committed),
        None => {}
    }
    Ok(calls)
}

#[test]
fn every_origin_store_call_can_stop_before_and_after() {
    let create_calls = creation(Seed::None, None).unwrap();
    assert_eq!(
        create_calls,
        [
            Call::Gather(vec![
                CATALOG.into(),
                head_key(ID),
                exact_collection::layout::layout_key(ID)
            ]),
            Call::Seek(b"C\x01".to_vec(), 1),
            Call::Commit(Durability::Strict, 2),
        ]
    );
    let edit_calls = edit(Seed::None, None).unwrap();
    assert!(matches!(
        edit_calls.as_slice(),
        [Call::Get(key), Call::Gather(keys), Call::Commit(Durability::Strict, 7)]
        if key == &head_key(ID) && keys.len() == 6
    ));
    for phase in [Stop::Before, Stop::After] {
        for index in 0..create_calls.len() {
            let seen = creation(Seed::None, Some((index, phase))).unwrap();
            assert_eq!(seen, create_calls[..=index], "creation {index} {phase:?}");
        }
        for index in 0..edit_calls.len() {
            let seen = edit(Seed::None, Some((index, phase))).unwrap();
            assert_eq!(seen, edit_calls[..=index], "edit {index} {phase:?}");
        }
    }
    println!("6 creation stops, 6 edit stops, and a return-before-drop control for each");
}

#[test]
fn origin_seeds_refuse_divided_publication_and_missing_records() {
    let split = creation(Seed::SplitCreation, None).unwrap_err();
    assert_eq!(
        split,
        "creation left the catalog and head in separate batches"
    );
    println!("split creation: {split}");
    let split = edit(Seed::SplitEdit, None).unwrap_err();
    assert_eq!(split, "the reopened run differs from the state at its head");
    println!("split edit: {split}");
    for (name, seed, message) in [
        (
            "missing locator",
            Seed::MissingLocator,
            "ordered run differs",
        ),
        (
            "head omitted with rows",
            Seed::MissingPublishedHead,
            "head differs",
        ),
        (
            "absent remove without head advance",
            Seed::StaticAbsentRemove,
            "head differs",
        ),
    ] {
        let dirs = Directories::default();
        let error = journey(|| Probe::new(store(&dirs), seed)).unwrap_err();
        assert!(error.contains(message), "{name}: {error}");
        println!("{name}: {error}");
    }
}
