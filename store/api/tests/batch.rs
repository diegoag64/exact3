use exact_store_api::{Batch, Operation, Refusal, MAX_BATCH_BYTES, MAX_KEY_BYTES, RESERVED_PREFIX};

#[test]
fn seeded_key_bounds_are_refused() {
    for key in [vec![], vec![1; MAX_KEY_BYTES + 1]] {
        assert!(matches!(
            Batch::new([Operation::Delete(key)]),
            Err(Refusal::KeyOutOfBounds { .. })
        ));
    }
    assert!(matches!(
        Batch::new([Operation::Delete(RESERVED_PREFIX.to_vec())]),
        Err(Refusal::ReservedKey)
    ));
    assert!(Batch::new([Operation::Delete(vec![0xff; MAX_KEY_BYTES])]).is_ok());
}

#[test]
fn seeded_batch_bounds_charge_six_bytes_for_every_submitted_entry() {
    let put = |length| Operation::Put(vec![1], vec![0; length]);
    let delete = || Operation::Delete(vec![1]);
    assert!(Batch::new([put(MAX_BATCH_BYTES - 7)]).is_ok());
    assert!(matches!(
        Batch::new([put(MAX_BATCH_BYTES - 6)]),
        Err(Refusal::BatchOutOfBounds)
    ));
    let batch = Batch::new([put(MAX_BATCH_BYTES - 14), delete()]).unwrap();
    assert_eq!(batch.entries().collect::<Vec<_>>(), [(&[1][..], None)]);
    assert_eq!(
        Batch::new([put(MAX_BATCH_BYTES - 13), delete()]),
        Err(Refusal::BatchOutOfBounds)
    );
}

#[test]
fn seeded_duplicate_keys_keep_the_last_operation() {
    let key = vec![1];
    let put = Operation::Put(key.clone(), vec![]);
    let delete = Operation::Delete(key.clone());
    let batch = Batch::new([put.clone(), delete.clone()]).unwrap();
    assert_eq!(
        batch.entries().collect::<Vec<_>>(),
        [(key.as_slice(), None)]
    );
    let batch = Batch::new([delete, put]).unwrap();
    assert_eq!(
        batch.entries().collect::<Vec<_>>(),
        [(key.as_slice(), Some(&[][..]))]
    );
}
