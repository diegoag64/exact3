use super::*;
use exact_store_api::Operation;
use std::time::Instant;

fn batch(keys: std::ops::Range<u32>) -> Batch {
    Batch::new(keys.map(|key| Operation::Put(key.to_be_bytes().to_vec(), vec![42; 64]))).unwrap()
}

fn measure(rows: u32, defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let mut directory = directory(TestHost::default(), defect);
    directory.inner.options = never_frozen();
    let counts = &directory.host.counts;
    let mut store = directory.open(dir, 1).unwrap();
    for start in (0..rows).step_by(1_000) {
        store
            .commit(
                &batch(start..(start + 1_000).min(rows)),
                Durability::Relaxed,
            )
            .unwrap();
    }
    store.commit(&Batch::default(), Durability::Strict).unwrap();

    for (size, durability) in [
        (1, Durability::Strict),
        (100, Durability::Strict),
        (1, Durability::Relaxed),
    ] {
        let edit = batch(0..size);
        let before = store.log.end;
        counts.set(Calls::default());
        let start = Instant::now();
        store.commit(&edit, durability).unwrap();
        let time = start.elapsed();
        let calls = counts.get();
        let strict = u64::from(durability == Durability::Strict);
        // Two manifest lengths and reads, one log write, and one flush only for strict.
        if (
            calls.lengths,
            calls.reads,
            calls.writes,
            calls.flushes,
            calls.trims,
        ) != (2, 2, 1, strict, 0)
        {
            return Err("commit exceeded its file call bound");
        }
        let logical = u64::from(size) * 68;
        let raw = logical + u64::from(size) * 6 + 32;
        assert!(calls.written_bytes <= raw + 8 * raw.div_ceil(4088));
        let charged = store.log.end - before;
        assert!(charged <= calls.written_bytes + 4095 * strict);
        let ratio = calls.written_bytes as f64 / logical as f64;
        println!("{rows} rows, {size} edits {durability:?}: {calls:?}; {ratio:.3} written/logical; {charged} bytes of log including padding; {time:?}");
    }
    counts.set(Calls::default());
    let start = Instant::now();
    assert_eq!(store.get(&0u32.to_be_bytes()), Ok(Some(vec![42; 64])));
    let get = start.elapsed();
    assert_eq!(counts.get(), Calls::default());
    let mut visited = 0;
    let start = Instant::now();
    store
        .range(Range { limit: 200, ..ALL }, &mut |_, _| {
            visited += 1;
            true
        })
        .unwrap();
    println!(
        "{rows} rows, get {get:?}, range {:?}, {visited} rows, {:?}",
        start.elapsed(),
        counts.get()
    );
    assert_eq!(visited, 200);
    assert_eq!(counts.get(), Calls::default());

    assert_eq!(
        store.get_many(&[&0u32.to_be_bytes(), &u32::MAX.to_be_bytes()]),
        Ok(vec![Some(vec![42; 64]), None])
    );
    assert_eq!(store.maintain(), Ok(false));
    assert_eq!(counts.get(), Calls::default());
    let disk = store.space().unwrap().disk;
    assert_eq!(
        counts.get(),
        Calls {
            // The known manifests and live log, plus the two requested numbers.
            lengths: 5,
            ..Calls::default()
        }
    );
    let mut files = directory.host.dirs.borrow()[dir].0.clone();
    let log = files.len(2).unwrap();
    // A finished log can still be present if the host was interrupted during removal.
    files.create(3).unwrap();
    log::initialize(&mut files, 3, 1, 0).unwrap();
    directory.close(store).unwrap();
    counts.set(Calls::default());
    let start = Instant::now();
    let reopened = directory.open(dir, 1).unwrap();
    let time = start.elapsed();
    let calls = counts.get();
    assert_eq!(reopened.get(&0u32.to_be_bytes()), Ok(Some(vec![42; 64])));
    assert_eq!(files.present(), [0, 1, 2]);
    let finished = 1;
    println!(
        "{rows} rows, open over {log} log bytes and {finished} finished file: {calls:?}; {time:?}"
    );
    if calls.lengths > 3
        || calls.reads > log.div_ceil(log::SPAN) + 3
        || calls.read_bytes > disk + 4096
        || calls.writes != 0
        || calls.flushes != 1
        || calls.trims > 2
    {
        return Err("open exceeded its file call bound");
    }
    Ok(())
}

#[test]
fn web_file_work_law() {
    measure(1000, Defect::None).unwrap();
}

#[test]
fn seeded_excess_file_work() {
    excess_file_work(1000);
}

#[test]
fn seeded_excess_open_work() {
    excess_open_work(1000);
}

#[test]
#[ignore = "hourly: the file work law and its two seeds at 64,000 rows"]
fn hourly_web_file_work_law_and_its_seeds_at_64_000_rows() {
    measure(64000, Defect::None).unwrap();
    excess_file_work(64000);
    excess_open_work(64000);
}

fn excess_file_work(rows: u32) {
    assert_eq!(
        measure(rows, Defect::ExtraRead),
        Err("commit exceeded its file call bound")
    );
    println!("{rows} rows: commit exceeded its file call bound");
}

fn excess_open_work(rows: u32) {
    assert_eq!(
        measure(rows, Defect::ExtraOpenLength),
        Err("open exceeded its file call bound")
    );
    println!("{rows} rows: open exceeded its file call bound");
}
