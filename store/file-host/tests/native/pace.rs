use exact_store_api::{Batch, Durability, Operation, Refusal, Store, StoreDirectory};
use exact_store_file_host::NativeDirectory;
use exact_store_web::Options;

/// The caller pays one slice, then checks admission again. A paced offer never
/// reaches the store's refusal at either replay bound.
#[test]
fn strict_fill_stays_inside_the_log_bounds() {
    let dir = tempfile::tempdir().unwrap();
    let options = Options::default();
    let mut h = NativeDirectory::new(1, options)
        .create(dir.path(), 1, 1)
        .unwrap();
    let start = std::time::Instant::now();
    let (mut total, mut max, mut holds) = (0, 0, 0);
    for base in (0..512_000u32).step_by(100) {
        let batch = Batch::new(
            (base..base + 100).map(|n| Operation::Put(n.to_be_bytes().to_vec(), vec![0x76; 342])),
        )
        .unwrap();
        let bytes = 4 + 100 * (8 + 4 + 342);
        let mut slices = 0;
        if h.commit_held(bytes) {
            assert_eq!(h.commit(&batch, Durability::Strict), Err(Refusal::Busy));
            holds += 1;
        }
        while h.commit_held(bytes) {
            h.maintain().unwrap();
            slices += 1;
        }
        assert_eq!(
            h.commit(&batch, Durability::Strict),
            Ok(()),
            "log bound refused batch at row {base}"
        );
        assert!(h.pace().held <= exact_store_web::Pace::FULL);
        total += slices;
        max = max.max(slices);
    }
    while h.maintain().unwrap() {}
    assert!(holds > 0);
    drop(h);
    let h = NativeDirectory::new(1, options)
        .open(dir.path(), 1)
        .unwrap();
    let mut count = 0u32;
    h.range(
        exact_store_api::Range {
            lo: exact_store_api::Bound::Unbounded,
            hi: exact_store_api::Bound::Unbounded,
            limit: usize::MAX,
            reverse: false,
        },
        &mut |key, value| {
            assert_eq!(key, count.to_be_bytes());
            assert_eq!(value, &[0x76; 342]);
            count += 1;
            true
        },
    )
    .unwrap();
    assert_eq!(count, 512_000);
    println!(
        "strict fill {count} rows, {holds} holds, {total} slices, max {max}, {:?}",
        start.elapsed()
    );
}
