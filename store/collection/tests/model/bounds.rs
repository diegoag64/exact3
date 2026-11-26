use crate::{durable::audit_order, fixture::*};
use exact_collection::{
    storage::{head_key, order_key, primary_key, state_key, PrimaryRecord},
    Engine,
};
use exact_collection_api::*;
use exact_store_api::{
    Batch as WriteBatch, Durability as Flush, Operation, Store, StoreDirectory, MAX_BATCH_BYTES,
    MAX_KEY_BYTES,
};
use exact_store_memory::Directories;
use std::path::Path;

fn engine() -> Engine<'static, exact_store_memory::Memory> {
    let directories = Directories::default();
    Engine::new(&SCHEMA, directories.open(Path::new("bounds"), 1).unwrap())
}

#[test]
fn complete_primary_and_order_keys_have_the_store_limit() {
    let mut engine = engine();
    // For this shape the order key is the longer complete key.
    let descriptor = SCHEMA.collection(MESSAGES).unwrap();
    let sample = descriptor.position(&message("", 0.0)).unwrap();
    let overhead = order_key(descriptor, &sample, 0).unwrap().len();
    let id = "x".repeat(MAX_KEY_BYTES - overhead);
    let last = message(&id, 0.0);
    let wanted = batch(1, [delta(DeltaEdit::Put(last.clone()))]);
    let bad = batch(1, [delta(DeltaEdit::Put(message(&format!("{id}x"), 0.0)))]);
    assert_eq!(engine.apply(&bad), ApplyReply::Refused(Refusal::WrongKey));
    assert_eq!(engine.resume(CHAT).unwrap().head, 0);
    assert!(matches!(engine.apply(&wanted), ApplyReply::Accepted(_)));
    assert_eq!(engine.lookup(MESSAGES, &key(&id)).unwrap(), Some(last));
    assert_eq!(
        engine.lookup(MESSAGES, &key(&"x".repeat(MAX_KEY_BYTES))),
        Err(Refusal::WrongKey)
    );
    let remove = batch(
        2,
        [delta(DeltaEdit::Remove(key(&"x".repeat(MAX_KEY_BYTES))))],
    );
    assert_eq!(
        engine.apply(&remove),
        ApplyReply::Refused(Refusal::WrongKey)
    );
    assert_eq!(engine.resume(CHAT).unwrap().head, 1);
    audit_order(&SCHEMA, engine.store()).unwrap();
}

#[test]
fn byte_limit_charges_overwritten_primary_entries_and_accepts_the_exact_limit() {
    let mut engine = engine();
    let descriptor = SCHEMA.collection(MESSAGES).unwrap();
    let mut row = message("a", 0.0);
    let position = descriptor.position(&row).unwrap();
    let primary_len = primary_key(descriptor, &key("a")).unwrap().len();
    let order_len = order_key(descriptor, &position, 0).unwrap().len();
    let record = PrimaryRecord {
        body: row.clone(),
        identity: Identity {
            collection: MESSAGES,
            key: key("a"),
        },
        position,
        generation: 0,
        stamp: 1,
    };
    let once = 6 + head_key(CHAT).len() + 8 + 6 + order_len;
    let primary = 6 + primary_len + record.encode().unwrap().len();
    let padding = MAX_BATCH_BYTES - once - 2 * primary;
    row.fields[4] = Value::Text(format!("body{}", "x".repeat(padding / 2)));
    let mut second = row.clone();
    let Value::Text(text) = &mut second.fields[4] else {
        unreachable!()
    };
    if padding % 2 == 1 {
        text.push('x');
    }
    let valid = batch(
        1,
        [
            delta(DeltaEdit::Put(row.clone())),
            delta(DeltaEdit::Put(second.clone())),
        ],
    );
    text_one_byte_more(&mut second);
    let excess = batch(
        1,
        [delta(DeltaEdit::Put(row)), delta(DeltaEdit::Put(second))],
    );
    assert_eq!(
        engine.apply(&excess),
        ApplyReply::Refused(Refusal::OversizeBatch(Size {
            actual: MAX_BATCH_BYTES as u64 + 1,
            limit: MAX_BATCH_BYTES as u64,
        }))
    );
    assert_eq!(
        engine.resume(CHAT).unwrap(),
        Resume {
            head: 0,
            tokens: vec![]
        }
    );
    assert_eq!(engine.lookup(MESSAGES, &key("a")).unwrap(), None);
    assert!(matches!(engine.apply(&valid), ApplyReply::Accepted(_)));
    audit_order(&SCHEMA, engine.store()).unwrap();
}

fn text_one_byte_more(row: &mut Row) {
    let Value::Text(text) = &mut row.fields[4] else {
        unreachable!()
    };
    text.push('x');
}

#[test]
fn future_slices_refuse_without_reserving_the_number() {
    let mut engine = engine();
    for (edit, refusal, remedy) in [
        (
            DeltaEdit::Mark(Mark {
                span: all(),
                coverage: Coverage::Hole,
            }),
            Refusal::AwaitingMarks,
            "send point edits until slice 5 adds marks",
        ),
        (
            DeltaEdit::Replace(Page {
                ticket: Ticket {
                    grant: 1,
                    source: CHAT,
                    collection: MESSAGES,
                    span: all(),
                    captured_seq: 0,
                    nonce: 1,
                },
                served_position: None,
                rows: vec![],
            }),
            Refusal::AwaitingPages,
            "send point edits until slice 6 adds pages",
        ),
    ] {
        let input = batch(
            1,
            [delta(DeltaEdit::Put(message("staged", 0.0))), delta(edit)],
        );
        assert_eq!(refusal.remedy(), remedy);
        assert_eq!(
            roundtrip(&engine.apply(&input)),
            ApplyReply::Refused(refusal)
        );
        assert_eq!(engine.resume(CHAT).unwrap().head, 0);
        assert_eq!(engine.lookup(MESSAGES, &key("staged")).unwrap(), None);
    }
    assert!(matches!(
        engine.apply(&batch(1, [])),
        ApplyReply::Accepted(_)
    ));
    audit_order(&SCHEMA, engine.store()).unwrap();
}

#[test]
fn repeat_at_exhaustion_does_not_wrap_to_a_new_head() {
    let engine = engine();
    let mut store = engine.into_store();
    let start = WriteBatch::new([
        Operation::Put(head_key(CHAT), (u64::MAX - 1).to_be_bytes().into()),
        Operation::Put(state_key(CHAT), vec![0, 255]),
    ])
    .unwrap();
    store.commit(&start, Flush::Strict).unwrap();
    let mut engine = Engine::new(&SCHEMA, store);
    assert!(matches!(
        engine.apply(&batch(u64::MAX, [])),
        ApplyReply::Accepted(_)
    ));
    assert_eq!(
        engine.apply(&batch(u64::MAX - 1, [])),
        ApplyReply::Repeated(u64::MAX)
    );
    assert_eq!(
        engine.apply(&batch(0, [])),
        ApplyReply::Refused(Refusal::Exhausted)
    );
    assert_eq!(
        engine.resume(CHAT).unwrap(),
        Resume {
            head: u64::MAX,
            tokens: vec![0, 255]
        }
    );
}

#[test]
fn ordered_bytes_hold_a_second_shape_and_descending_prefix() {
    use crate::reference::Reference;
    let collections = [Collection {
        id: 7,
        holding: Holding::Windowed,
        shape: 1,
        version: 1,
        fields: &[Field {
            number: 1,
            scalar: Scalar::Boolean,
            nullable: false,
        }],
        primary: &[1],
        order: &[Projection {
            field: 1,
            descending: true,
        }],
        prefix_len: 1,
    }];
    let schema = Descriptor {
        sources: &[Source {
            id: 3,
            collections: &[7],
        }],
        collections: &collections,
    };
    let directories = Directories::default();
    let mut engine = Engine::new(
        &schema,
        directories.open(Path::new("ordered-bytes"), 1).unwrap(),
    );
    let mut reference = Reference::new(&schema, 1);
    let row = |value| Row {
        shape: 1,
        version: 1,
        fields: vec![Value::Boolean(value)],
    };
    let mut input = batch(
        1,
        [
            delta(DeltaEdit::Put(row(false))),
            delta(DeltaEdit::Put(row(true))),
        ],
    );
    input.state = SourceState::Advance(Advance {
        expected: vec![],
        next: vec![0, 255],
    });
    assert_eq!(engine.apply(&input), reference.apply(input));
    audit_order(&schema, engine.store()).unwrap();
    let primary = b"C\x01\0\0\0\x07\x01\x01";
    let order = b"C\x01\0\0\0\x07\x02\0\0\0\x01\xfe\0\0\0\0\0\0\0\0\x01\x01";
    let encoded =
        "01 00000001 00000001 00000006 00000001 0401 00000007 00000001 0401 00000001 0401 00000001 0401 0000000000000000 0000000000000001";
    let bytes = engine.store().get(primary).unwrap().unwrap();
    use std::fmt::Write;
    let mut hex = String::new();
    for byte in &bytes {
        write!(&mut hex, "{byte:02x}").unwrap();
    }
    assert_eq!(hex, encoded.replace(' ', ""));
    assert_eq!(engine.store().get(order).unwrap(), Some(vec![]));
    assert_eq!(
        engine.store().get(b"S\x01\0\0\0\x03head").unwrap(),
        Some(1u64.to_be_bytes().into())
    );
    assert_eq!(
        engine.store().get(b"S\x01\0\0\0\x03state").unwrap(),
        Some(vec![0, 255])
    );
    assert_eq!(
        engine.lookup(7, &[Value::Boolean(true)]).unwrap(),
        Some(row(true))
    );
    let mut seen = Vec::new();
    engine
        .store()
        .range(
            exact_store_api::Range {
                lo: exact_store_api::Bound::Included(order.as_slice()),
                hi: exact_store_api::Bound::Unbounded,
                limit: 2,
                reverse: false,
            },
            &mut |key, _| {
                seen.push(key[11]);
                true
            },
        )
        .unwrap();
    assert_eq!(seen, [0xfe, 0xff]);
}

#[test]
fn an_identical_put_stamps_the_successor_and_a_repeat_preserves_it() {
    let mut engine = engine();
    let descriptor = SCHEMA.collection(MESSAGES).unwrap();
    let input = |seq, at| batch(seq, [delta(DeltaEdit::Put(message("same", at)))]);
    let primary = primary_key(descriptor, &key("same")).unwrap();
    let stamp = |engine: &Engine<'_, exact_store_memory::Memory>| {
        PrimaryRecord::decode(&engine.store().get(&primary).unwrap().unwrap())
            .unwrap()
            .stamp
    };
    assert!(matches!(
        engine.apply(&input(1, 0.0)),
        ApplyReply::Accepted(_)
    ));
    assert_eq!(stamp(&engine), 1);
    assert!(matches!(
        engine.apply(&input(2, -0.0)),
        ApplyReply::Accepted(Ack {
            counts: Counts { identical: 1, .. },
            ..
        })
    ));
    assert_eq!(stamp(&engine), 2);
    assert_eq!(engine.apply(&input(1, 42.0)), ApplyReply::Repeated(2));
    assert_eq!(stamp(&engine), 2);
    assert_eq!(
        engine.lookup(MESSAGES, &key("same")).unwrap(),
        Some(message("same", 0.0))
    );
    audit_order(&SCHEMA, engine.store()).unwrap();
}
