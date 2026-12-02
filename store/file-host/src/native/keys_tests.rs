//! A range's window admits a row only while its key fits beside the keys held (LLP
//! 1172.026.004.002.002 §2.5), seen through the reads a range makes.
use super::*;
use exact_store_api::{Bound, Operation, Range};
use exact_store_web::native::runs::Seed;

/// A 1,000-byte key whose first four bytes are `n`.
fn key(n: u32) -> Vec<u8> {
    let mut key = vec![b'k'; 1000];
    key[..4].copy_from_slice(&n.to_be_bytes());
    key
}

/// The value reads of a whole range over rows of 1,000-byte keys: a value apart of 1 KiB
/// opening each of the range's windows of 16, 32, … 1,024 rows (rows 0, 16, … 1,008), so its
/// eighth begins at row 2,032 with a window of 1 MiB, whose keys fill it at 1,048 rows; one
/// more value apart at row 3,080, the 1,049th; one-byte inline values between. The values
/// apart lie end to end in one value file.
fn reads_across_a_window_of_keys(seed: Seed) -> Vec<u64> {
    let root = tempfile::tempdir().unwrap();
    let options = Options {
        freeze_bytes: 1,
        ..Options::default()
    };
    let mut h = NativeDirectory::new(7, options)
        .with_seed(seed)
        .create(root.path(), 11, 1)
        .unwrap();
    let apart = [0, 16, 48, 112, 240, 496, 1_008, 2_032, 3_080];
    let rows = (0..=3_080u32).map(|n| {
        let len = if apart.contains(&n) { 1024 } else { 1 };
        Operation::Put(key(n), vec![n as u8; len])
    });
    h.commit(&Batch::new(rows).unwrap(), Durability::Strict)
        .unwrap();
    while h.maintain().unwrap() {}
    let range = Range {
        lo: Bound::Unbounded,
        hi: Bound::Unbounded,
        limit: usize::MAX,
        reverse: false,
    };
    h.record_reads();
    let mut n = 0u32;
    h.range(range, &mut |k, v| {
        assert_eq!(k, key(n));
        assert!(v.iter().all(|&b| b == n as u8));
        n += 1;
        true
    })
    .unwrap();
    assert_eq!(n, 3_081);
    let files: Vec<u32> = h.value_files().iter().map(|f| f.0).collect();
    let trace = h.take_reads();
    (trace.extents.iter())
        .filter(|&&(advice, n, at, _)| !advice && files.contains(&n) && at >= UNIT as u64)
        .map(|e| e.3)
        .collect()
}

#[test]
fn a_range_window_closes_before_a_key_that_would_pass_its_bytes() {
    // Row 3,080's key would bring the eighth window's keys to 1,049,000 bytes: it opens the
    // ninth, so its value is read alone, not joined with row 2,032's.
    assert_eq!(reads_across_a_window_of_keys(Seed::None), [1024; 9]);
    // The seed admits keys without bound: both values in one window, one joined read.
    assert_eq!(
        reads_across_a_window_of_keys(Seed::UnboundedKeys),
        [1024, 1024, 1024, 1024, 1024, 1024, 1024, 2048]
    );
}
