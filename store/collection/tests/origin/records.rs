use super::{probe::*, *};
use exact_collection::storage::{order_key, primary_key, PrimaryRecord};
use exact_collection::ProjectedOrigin;
use exact_store_api::{Batch, Durability, Operation};

enum Damage {
    ZeroStamp,
    FutureStamp,
    LaterGeneration,
    MissingLocator,
    MissingPrimary,
}

fn rejects(damage: Damage, read: bool, collection: Collection<'_>) {
    rejects_with(
        damage,
        read,
        collection,
        Write::Put(row("b", "before damage")),
    );
}

fn rejects_with(damage: Damage, read: bool, collection: Collection<'_>, write: Write) {
    let dirs = Directories::default();
    let catalog = Descriptor {
        sources: &[],
        collections: &[collection],
    };
    let collection = &catalog.collections[0];
    let links = if collection.key_ascending() {
        None
    } else {
        ProjectedOrigin::LINKS
    };
    let mut engine = Engine::new_origin_selected(&catalog, store(&dirs), APP, NAME, links).unwrap();
    let zero = OriginPort::open(&mut engine, APP, NAME).unwrap();
    let value = row("b", "before damage");
    let at = collection.position(&value).unwrap();
    let primary = primary_key(collection, &at.key).unwrap();
    let locator = order_key(collection, &at, 0).unwrap();
    let EditDelivery::Answer(EditReply::Committed { head, .. }) =
        engine.edit(input(1, zero, vec![Write::Put(value)]))
    else {
        panic!("fixture edit must commit");
    };
    let mut raw = engine.into_store();
    let mut record = PrimaryRecord::decode(&raw.get(&primary).unwrap().unwrap(), None).unwrap();
    let changed = match damage {
        Damage::MissingLocator => Operation::Delete(locator),
        Damage::MissingPrimary => Operation::Delete(primary),
        bounds => {
            match bounds {
                Damage::ZeroStamp => record.stamp = 0,
                Damage::FutureStamp => record.stamp = head.seq + 1,
                Damage::LaterGeneration => record.generation = 1,
                Damage::MissingLocator | Damage::MissingPrimary => unreachable!(),
            }
            Operation::Put(primary, record.encode(None).unwrap())
        }
    };
    raw.commit(&Batch::new([changed]).unwrap(), Durability::Strict)
        .unwrap();
    let before = snapshot(&raw);
    let mut engine =
        Engine::new_origin_selected(&catalog, Probe::new(raw, Seed::None), APP, NAME, links)
            .unwrap();
    assert_eq!(OriginPort::open(&mut engine, APP, NAME), Ok(head));
    engine.store().calls.borrow_mut().clear();
    if read {
        assert_eq!(
            engine.read(&Cut::Low, false, 20),
            Err(OriginRefusal::Damaged)
        );
    } else {
        let edit = input(2, head, vec![write]);
        let op = edit.op;
        assert_eq!(engine.edit(edit), refused(op, OriginRefusal::Damaged));
    }
    assert_eq!(engine.head(), Err(OriginRefusal::Damaged));
    assert!(!engine
        .store()
        .calls
        .borrow()
        .iter()
        .any(|call| matches!(call, Call::Commit(..))));
    assert_eq!(snapshot(&store(&dirs)), before);
}

#[test]
fn origin_refuses_zero_stamp() {
    rejects(Damage::ZeroStamp, true, COLLECTION);
    rejects(Damage::ZeroStamp, false, COLLECTION);
}

#[test]
fn origin_read_refuses_a_future_stamp() {
    rejects(Damage::FutureStamp, true, COLLECTION);
}

#[test]
fn origin_edit_refuses_a_future_stamp() {
    rejects(Damage::FutureStamp, false, COLLECTION);
}

#[test]
fn origin_refuses_later_generation() {
    rejects(Damage::LaterGeneration, true, COLLECTION);
    rejects(Damage::LaterGeneration, false, COLLECTION);
}

#[test]
fn origin_read_refuses_missing_locator() {
    rejects(Damage::MissingLocator, true, COLLECTION);
    rejects(Damage::MissingLocator, true, PROJECTED);
}

#[test]
fn origin_edit_refuses_missing_locator() {
    rejects(Damage::MissingLocator, false, COLLECTION);
}

#[test]
fn origin_read_refuses_missing_primary() {
    rejects(Damage::MissingPrimary, true, COLLECTION);
}

#[test]
fn origin_edit_refuses_missing_primary() {
    rejects(Damage::MissingPrimary, false, COLLECTION);
    rejects(Damage::MissingPrimary, false, PROJECTED);
    rejects_with(
        Damage::MissingPrimary,
        false,
        PROJECTED,
        Write::Add(row("b", "before damage")),
    );
}

#[test]
fn origin_openers_require_a_nonnullable_string_or_number_projection() {
    for (scalar, nullable, admits) in [
        (Scalar::Boolean, false, false),
        (Scalar::Signed, false, false),
        (Scalar::Number, true, false),
        (Scalar::Number, false, true),
        (Scalar::Text, false, true),
    ] {
        let fields = [
            Field {
                number: 3,
                scalar: Scalar::Text,
                nullable: false,
                apart: None,
            },
            Field {
                number: 9,
                scalar,
                nullable,
                apart: None,
            },
        ];
        let schema = Descriptor {
            sources: &[],
            collections: &[Collection {
                fields: &fields,
                ..PROJECTED
            }],
        };
        let durable = Engine::new_origin_selected(
            &schema,
            store(&Directories::default()),
            APP,
            NAME,
            ProjectedOrigin::LINKS,
        );
        let interim = OriginInterim::admit_selected(
            &schema,
            APP,
            NAME,
            Some(exact_collection_api::origin::EditLink::PROJECTED),
        );
        if admits {
            assert!(durable.is_ok() && interim.is_ok());
        } else {
            assert_eq!(
                durable.err(),
                Some(OriginRefusal::InvalidCatalog),
                "{scalar:?}"
            );
            assert_eq!(
                interim.err(),
                Some(OriginRefusal::InvalidCatalog),
                "{scalar:?}"
            );
        }
    }
}

#[test]
fn origin_cuts_use_order_then_primary_ties() {
    let dirs = Directories::default();
    let mut engine = Engine::new_origin(&SCHEMA, store(&dirs), APP, NAME).unwrap();
    let mut interim = OriginInterim::admit(&SCHEMA, APP, NAME).unwrap();
    let head = OriginPort::open(&mut engine, APP, NAME).unwrap();
    assert_eq!(interim.open(APP, NAME), Ok(head));
    let edit = input(
        1,
        head,
        ["a", "b", "b\0", "c"]
            .map(|id| Write::Put(row(id, id)))
            .to_vec(),
    );
    assert_eq!(engine.edit(edit.clone()), interim.edit(edit));
    for order in ["", "b", "b\0", "z"] {
        for primary in ["a", "b", "b\0", "z"] {
            let position = Position {
                order: key(order),
                key: key(primary),
            };
            for cut in [Cut::Before(position.clone()), Cut::After(position)] {
                for reverse in [false, true] {
                    assert_eq!(
                        engine.read(&cut, reverse, 2),
                        interim.read(&cut, reverse, 2),
                        "{cut:?} reverse {reverse}"
                    );
                }
            }
        }
    }
}

#[test]
fn origin_repeated_puts_charge_only_the_final_batch() {
    use exact_store_api::MAX_BATCH_BYTES;
    let dirs = Directories::default();
    let mut engine =
        Engine::new_origin(&SCHEMA, Probe::new(store(&dirs), Seed::None), APP, NAME).unwrap();
    let zero = OriginPort::open(&mut engine, APP, NAME).unwrap();
    engine.store().calls.borrow_mut().clear();
    let title = "x".repeat(MAX_BATCH_BYTES - 1024);
    let mut writes = vec![Write::Put(row("b", &title)); 7];
    writes.push(Write::Put(row("b", &format!("last{title}"))));
    let edit = input(1, zero, writes);
    let EditDelivery::Answer(EditReply::Committed { head, .. }) = engine.edit(edit) else {
        panic!("one final row must fit the encoded batch");
    };
    assert!(matches!(
        engine.store().calls.borrow().as_slice(),
        [Call::Get(_), Call::Gather(keys), Call::Commit(Durability::Strict, 3)] if keys.len() == 2
    ));
    let window = engine.read(&Cut::Low, false, 2).unwrap();
    assert_eq!(window.head, head);
    assert_eq!(window.rows.len(), 1);
    assert!(window.rows[0].row == row("b", &format!("last{title}")));
}

#[test]
fn origin_stages_final_key_outcomes_and_refuses_at_statement_index() {
    let dirs = Directories::default();
    let mut engine =
        Engine::new_origin(&SCHEMA, Probe::new(store(&dirs), Seed::None), APP, NAME).unwrap();
    let zero = OriginPort::open(&mut engine, APP, NAME).unwrap();
    engine.store().calls.borrow_mut().clear();
    let edit = input(
        1,
        zero,
        vec![
            Write::Put(row("a", "first")),
            Write::Remove(key("a")),
            Write::Add(row("a", "final")),
            Write::Put(row("b", "cancelled")),
            Write::Remove(key("b")),
        ],
    );
    let EditDelivery::Answer(EditReply::Committed { head, .. }) = engine.edit(edit) else {
        panic!("put, remove, add must commit the final row");
    };
    assert!(matches!(
        engine.store().calls.borrow().as_slice(),
        [Call::Get(_), Call::Gather(keys), Call::Commit(Durability::Strict, 3)] if keys.len() == 4
    ));
    let window = engine.read(&Cut::Low, false, 3).unwrap();
    assert_eq!(window.head, head);
    assert_eq!(window.rows.len(), 1);
    assert_eq!(window.rows[0].row, row("a", "final"));

    let before = snapshot(&store(&dirs));
    let edit = input(
        2,
        head,
        vec![
            Write::Put(row("b", "first")),
            Write::Remove(key("b")),
            Write::Add(row("b", "second")),
            Write::Add(row("b", "refused")),
        ],
    );
    let op = edit.op;
    assert_eq!(
        engine.edit(edit),
        refused(op, OriginRefusal::KeyPresent { index: 3 })
    );
    assert_eq!(snapshot(&store(&dirs)), before);
}
