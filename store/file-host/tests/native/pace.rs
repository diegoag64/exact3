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
        if h.commit_held(bytes, 100) {
            assert_eq!(h.commit(&batch, Durability::Strict), Err(Refusal::Busy));
            holds += 1;
        }
        let bound = h.held_slice_bound();
        while h.commit_held(bytes, 100) {
            if h.commit_held(0, 0) {
                h.maintain().unwrap();
            } else {
                h.maintain_for_commit().unwrap();
            }
            slices += 1;
            assert!(slices <= bound, "bulk admission exceeded {bound} slices");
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

fn row(key: u8, bytes: usize) -> Batch {
    Batch::new([Operation::Put(vec![key], vec![key; bytes])]).unwrap()
}

fn replay_room(
    small: usize,
    mut slice: impl FnMut(&mut exact_store_file_host::Handle) -> Result<bool, Refusal>,
) -> Result<(), &'static str> {
    let dir = tempfile::tempdir().unwrap();
    let options = Options::default();
    let directory = NativeDirectory::new(1, options);
    let mut store = directory.create(dir.path(), 1, 1).unwrap();
    while store.maintain().unwrap() {}
    store.commit(&row(1, small), Durability::Relaxed).unwrap();

    let reserve = 65_562;
    let limit = exact_store_api::MAX_BATCH_BYTES - reserve - 7;
    let page = row(2, limit);
    let too_large = row(2, limit + 1);
    assert!(store.commit_held(limit + 13, 1));
    assert!(!store.commit_held(0, 0));
    assert!(!store.commit_held(limit + 14, 1));
    store.take_io();
    let before = store.pace().added;
    assert_eq!(
        store.commit(&too_large, Durability::Relaxed),
        Err(Refusal::BatchOutOfBounds)
    );
    assert_eq!(store.commit(&page, Durability::Relaxed), Err(Refusal::Busy));
    assert_eq!(store.get(&[2]).unwrap(), None);
    let io = store.take_io();
    assert_eq!(
        (io.maintenance_slices, io.write_calls, io.sync_calls),
        (0, 0, 0)
    );

    // The pending offer was dropped. A normal queue turn leaves the small log alone.
    assert!(!store.maintain().unwrap());
    assert_eq!(store.pace().added, before);
    assert_eq!(store.take_io().write_calls, 0);

    // Reoffer the same page. A small live log with one value has at most two
    // streams of its size plus a tear unit (input and output), and eight calls
    // for the file requests, freeze, run metadata, publication and retirement.
    let bound = 2 * (small + 4096).div_ceil(options.slice_bytes) + 8;
    let started = std::time::Instant::now();
    for calls in 1..=bound {
        let more = slice(&mut store).unwrap();
        match store.commit(&page, Durability::Relaxed) {
            Err(Refusal::Busy) if !more => return Err("large page still busy at rest"),
            Err(Refusal::Busy) => continue,
            reply => reply.unwrap(),
        }
        let edit = row(1, 65_536 - 13);
        store.take_io();
        store.commit(&edit, Durability::Strict).unwrap();
        let io = store.take_io();
        assert_eq!(
            (
                io.maintenance_slices,
                io.sync_calls,
                io.renames,
                io.directory_syncs
            ),
            (0, 1, 0, 0)
        );
        assert_eq!(
            store.commit(&row(3, 0), Durability::Relaxed),
            Err(Refusal::Busy),
            "replay ceiling allowed a second edit after the reservation filled"
        );
        while store.maintain().unwrap() {}
        drop(store);
        let store = directory.open(dir.path(), 1).unwrap();
        assert_eq!(store.get(&[1]).unwrap(), Some(vec![1; 65_536 - 13]));
        assert_eq!(store.get(&[2]).unwrap(), Some(vec![2; limit]));
        assert_eq!(store.get(&[3]).unwrap(), None);
        println!(
            "{small} log bytes, {calls}/{bound} slices, one edit barrier, {:?}",
            started.elapsed()
        );
        return Ok(());
    }
    Err("large page exceeded its flush slice bound")
}

#[test]
fn native_replay_room_is_reserved_for_a_light_edit() {
    for small in [120 << 10, 960 << 10] {
        assert_eq!(
            replay_room(small, exact_store_file_host::Handle::maintain_for_commit),
            Ok(())
        );
    }
    let refusal = replay_room(120 << 10, Store::maintain).unwrap_err();
    assert_eq!(refusal, "large page still busy at rest");
    println!("{refusal}");
}

#[test]
fn native_reservation_includes_padding_when_a_relaxed_page_freezes() {
    let dir = tempfile::tempdir().unwrap();
    let options = Options {
        backpressure_bytes: 4_206_700,
        ..Options::default()
    };
    let mut store = NativeDirectory::new(1, options)
        .create(dir.path(), 1, 1)
        .unwrap();
    while store.maintain().unwrap() {}
    let limit = exact_store_api::MAX_BATCH_BYTES - 65_562 - 7;
    // The largest page clears an unpadded check, but its freeze can spend
    // some of the extent left for the edit.
    assert_eq!(
        store.commit(&row(1, limit), Durability::Relaxed),
        Err(Refusal::BatchOutOfBounds)
    );
    assert_eq!(store.get(&[1]).unwrap(), None);
    store
        .commit(&row(1, limit - 4096), Durability::Relaxed)
        .unwrap();
    assert!(store.maintain().unwrap());
    store.take_io();
    store
        .commit(&row(2, 65_536 - 13), Durability::Strict)
        .unwrap();
    let io = store.take_io();
    assert_eq!((io.maintenance_slices, io.sync_calls), (0, 1));
}

#[test]
fn native_replay_entry_bound_leaves_thirty_two_entries_for_the_edit() {
    let dir = tempfile::tempdir().unwrap();
    let options = Options {
        replay_entries: 64,
        ..Options::default()
    };
    let mut store = NativeDirectory::new(1, options)
        .create(dir.path(), 1, 1)
        .unwrap();
    let batch = |keys: std::ops::Range<u8>, body: usize| {
        Batch::new(keys.map(|key| Operation::Put(vec![key], vec![key; body]))).unwrap()
    };
    store.take_io();
    assert_eq!(
        store.commit(&batch(0..33, 2_100), Durability::Relaxed),
        Err(Refusal::BatchOutOfBounds)
    );
    assert_eq!(store.take_io().write_calls, 0);
    store
        .commit(&batch(0..32, 2_100), Durability::Relaxed)
        .unwrap();
    store.take_io();
    store.commit(&batch(32..64, 0), Durability::Strict).unwrap();
    let io = store.take_io();
    assert_eq!((io.maintenance_slices, io.sync_calls), (0, 1));
    assert_eq!(
        store.commit(&row(64, 0), Durability::Relaxed),
        Err(Refusal::Busy)
    );
    assert_eq!(store.take_io().write_calls, 0);
}
