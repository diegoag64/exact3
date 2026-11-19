use super::{Check, Difference};
use exact_store_api::{
    Batch, Bound::*, Durability, Operation, Range, Refusal, Store, StoreDirectory,
};
use std::path::Path;

pub fn named_answers(directory: &impl StoreDirectory, partition: &Path) {
    let mut store = directory.open(partition, 1).unwrap();
    let (a, prefix, b, c, absent) = (&[0][..], &[0, 0][..], &[128][..], &[255][..], &[99][..]);
    let maximum = &[255; exact_store_api::MAX_KEY_BYTES][..];
    let put = |key: &[u8], value: &[u8]| Operation::Put(key.to_vec(), value.to_vec());
    let delete = |key: &[u8]| Operation::Delete(key.to_vec());
    let batch = Batch::new([
        put(c, &[33]),
        put(maximum, &[44]),
        put(a, &[11]),
        put(prefix, &[]),
        put(b, &[55]),
        put(b, &[22]),
        delete(absent),
        put(absent, &[99]),
        delete(absent),
        delete(&[100]),
    ])
    .unwrap();
    store.commit(&batch, Durability::Strict).unwrap();
    assert_eq!(directory.destroy(partition), Err(Refusal::Busy));

    let records = [
        (a, &[11][..]),
        (prefix, &[][..]),
        (b, &[22][..]),
        (c, &[33][..]),
        (maximum, &[44][..]),
    ];
    for (lo, hi, reverse, limit, stop, expected) in [
        (
            Unbounded,
            Unbounded,
            false,
            usize::MAX,
            false,
            &[0, 1, 2, 3, 4][..],
        ),
        (
            Unbounded,
            Unbounded,
            true,
            usize::MAX,
            false,
            &[4, 3, 2, 1, 0][..],
        ),
        (Included(prefix), Included(b), false, 9, false, &[1, 2][..]),
        (Excluded(a), Excluded(c), false, 9, false, &[1, 2][..]),
        (Included(b), Unbounded, true, 1, false, &[4][..]),
        (Unbounded, Included(b), false, 2, false, &[0, 1][..]),
        (Unbounded, Excluded(b), true, 9, false, &[1, 0][..]),
        (Included(c), Included(c), false, 1, false, &[3][..]),
        (
            Included(maximum),
            Included(maximum),
            true,
            1,
            false,
            &[4][..],
        ),
        (Excluded(c), Included(c), false, 1, false, &[][..]),
        (Included(c), Included(a), false, 9, false, &[][..]),
        (Unbounded, Unbounded, false, 0, false, &[][..]),
        (Unbounded, Unbounded, false, 9, true, &[0][..]),
    ] {
        let mut visited = Vec::new();
        store
            .range(
                Range {
                    lo,
                    hi,
                    reverse,
                    limit,
                },
                &mut |key, value| {
                    visited.push((key.to_vec(), value.to_vec()));
                    !stop
                },
            )
            .unwrap();
        let wanted: Vec<_> = expected
            .iter()
            .map(|&index| {
                let (key, value) = records[index];
                (key.to_vec(), value.to_vec())
            })
            .collect();
        assert_eq!(visited, wanted, "{lo:?} {hi:?} {reverse} {limit} {stop}");
    }
    assert_eq!(store.get(prefix).unwrap(), Some(vec![]));
    assert_eq!(store.get(absent).unwrap(), None);
    assert_eq!(store.get(&[100]).unwrap(), None);
    assert_eq!(
        store.get_many(&[c, absent, prefix, c, a]).unwrap(),
        [
            Some(vec![33]),
            None,
            Some(vec![]),
            Some(vec![33]),
            Some(vec![11])
        ]
    );
    assert_eq!(store.get_many(&[]).unwrap(), []);
    let edge = exact_store_api::MAX_BATCH_BYTES - 14;
    let boundary = |bytes| Batch::new([Operation::Put(a.to_vec(), vec![55; bytes]), delete(a)]);
    assert_eq!(boundary(edge + 1), Err(Refusal::BatchOutOfBounds));
    assert_eq!(store.get(a), Ok(Some(vec![11])));
    store
        .commit(&boundary(edge).unwrap(), Durability::Strict)
        .unwrap();
    assert_eq!(store.get(a), Ok(None));
    store
        .commit(&Batch::new([delete(b)]).unwrap(), Durability::Relaxed)
        .unwrap();
    assert_eq!(store.get(b).unwrap(), None);
    store.commit(&Batch::default(), Durability::Strict).unwrap();
    directory.close(store).unwrap();
    directory.destroy(partition).unwrap();
    same_epoch_answers(directory, partition).unwrap_or_else(|error| panic!("{error}"));
}

pub fn same_epoch_answers(
    directory: &impl StoreDirectory,
    partition: &Path,
) -> Result<(), Difference> {
    let check = Check { seed: 0, step: 0 };
    let mut first = check.accept("first same-epoch handle", directory.open(partition, 1))?;
    let second = match directory.open(partition, 1) {
        Err(Refusal::Busy) => None,
        result => Some(check.accept("second same-epoch handle", result)?),
    };
    let batch = |key, value| Batch::new([Operation::Put(vec![key], vec![value])]).unwrap();
    check.accept(
        "first same-epoch commit",
        first.commit(&batch(1, 7), Durability::Strict),
    )?;
    if let Some(mut second) = second {
        check.equal(
            "same-epoch read through second handle",
            Ok(Some(vec![7])),
            second.get(&[1]),
        )?;
        check.accept(
            "second same-epoch commit",
            second.commit(&batch(2, 8), Durability::Strict),
        )?;
        check.equal(
            "same-epoch read through first handle",
            Ok(Some(vec![8])),
            first.get(&[2]),
        )?;
        check.accept("close second same-epoch handle", directory.close(second))?;
    }
    check.accept("close first same-epoch handle", directory.close(first))?;
    let reopened = check.accept("reopen at recorded epoch", directory.open(partition, 1))?;
    check.equal(
        "read after reopening at recorded epoch",
        Ok(Some(vec![7])),
        reopened.get(&[1]),
    )?;
    check.accept("close reopened handle", directory.close(reopened))?;
    check.accept(
        "destroy after same-epoch handles",
        directory.destroy(partition),
    )
}
