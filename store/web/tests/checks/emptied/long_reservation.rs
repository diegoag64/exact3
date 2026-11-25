use super::*;
use exact_store_api::MAX_KEY_BYTES;

fn reservation(rows: u32, longer: bool, under_reserve: bool) -> Result<(), (u64, u64)> {
    let started = Instant::now();
    let volume = Tight::new(1 << 40);
    let directory = WebDirectory::with_options(volume.clone(), never_frozen()).unwrap();
    let path = Path::new("");
    let mut store = directory.open(path, 1).unwrap();
    for half in [0..rows / 2, rows / 2..rows] {
        for start in (half.start..half.end).step_by(1_000) {
            let batch = Batch::new((start..(start + 1_000).min(half.end)).map(|row| {
                let mut key = key(row);
                if longer && row == 5 {
                    key.resize(MAX_KEY_BYTES, 0);
                }
                Operation::Put(key, vec![41; 300])
            }))
            .unwrap();
            store.commit(&batch, Durability::Relaxed).unwrap();
        }
        assert!(store.choose_job(Chosen::Flush(0)));
        settle(&mut store, &volume).unwrap();
    }
    // Keep one run outside the merge so its reservation is separate from the standing one.
    store
        .commit(&puts(rows..rows + 1, 300), Durability::Relaxed)
        .unwrap();
    assert!(store.choose_job(Chosen::Flush(0)));
    settle(&mut store, &volume).unwrap();
    drop(store);
    let mut store = directory.open(path, 2).unwrap();
    assert_eq!(store.runs.len(), 3);
    assert_eq!(
        store.runs[1..].iter().map(|run| run.rows).sum::<u64>(),
        u64::from(rows)
    );

    let next = puts(rows + 1..rows + 2, 300);
    let charge = |store: &WebStore<Tight>| {
        let reservation = store.reservation(&next, Durability::Strict).unwrap();
        let end = reservation.end(store.log.end).unwrap();
        store
            .charge(end, reservation.puts, reservation.max_key, true)
            .into_iter()
            .max()
            .unwrap()
    };
    let before = charge(&store);
    assert!(store.choose_job(Chosen::Oldest));
    volume.serve(&store);
    assert_eq!(store.maintain(), Ok(true));
    let merge = store.merge.as_mut().unwrap();
    assert_eq!((merge.job.from, merge.job.to, merge.offset), (1, 3, 0));
    if under_reserve {
        merge.reserve = u64::from(rows) * (format::ENTRY_HEADER + 40 + 300) as u64;
    }
    let (output, reserve) = (merge.file, merge.reserve);
    let during = charge(&store);
    volume.limit(during);
    volume.peak.set(volume.used());
    store.commit(&next, Durability::Strict).unwrap();
    settle(&mut store, &volume).unwrap();
    let written = volume.clone().len(output).unwrap();
    assert_eq!(store.runs.last().unwrap().rows, u64::from(rows));
    assert_eq!(volume.refused.get(), 0);
    assert!(volume.peak.get() <= during);
    let ratio = |bytes| bytes as f64 / written as f64;
    println!("{rows} rows, long key {longer}: merge wrote {written} B, reserved {reserve} B ({:.4}×); next commit before {before} B ({:.4}×), in flight {during} B ({:.4}×); peak {} B; {:?}", ratio(reserve), ratio(before), ratio(during), volume.peak.get(), started.elapsed());
    if written > reserve {
        return Err((written, reserve));
    }
    Ok(())
}

fn compare(rows: u32) {
    for longer in [false, true] {
        reservation(rows, longer, false).expect("the oldest merge exceeded its reservation");
    }
}

#[test]
fn one_long_key_reservation() {
    compare(8_000);
    compare(64_000);
}

#[test]
#[ignore = "a merge of 512,000 rows"]
fn hourly_one_long_key_reservation() {
    compare(512_000);
}

#[test]
fn seeded_oldest_merge_that_reserves_only_entry_bytes_is_refused() {
    let (written, reserved) = reservation(8_000, true, true).unwrap_err();
    assert!(written > reserved);
    println!("merge wrote {written} B under a reservation of {reserved} B");
}

#[test]
fn identical_run_metadata_hides_keys_that_can_become_separators() {
    let short = key(5);
    let mut long = short.clone();
    long.resize(MAX_KEY_BYTES, 0);
    // The two keys set the same six bits in their block's filter.
    long[MAX_KEY_BYTES - 4..].copy_from_slice(&1683u32.to_be_bytes());
    let excess = long.len() - short.len();
    let mut longest = key(8);
    longest.resize(MAX_KEY_BYTES, 0);
    let metadata = [&short, &long].map(|changed| {
        let volume = Tight::new(1 << 30);
        let directory = WebDirectory::with_options(volume.clone(), never_frozen()).unwrap();
        let path = Path::new("");
        let mut store = directory.open(path, 1).unwrap();
        let batch = Batch::new((0..20).map(|row| match row {
            5 => Operation::Put(
                changed.clone(),
                vec![41; 300 + MAX_KEY_BYTES - changed.len()],
            ),
            8 => Operation::Put(longest.clone(), vec![41; 300]),
            _ => Operation::Put(key(row), vec![41; 300]),
        }))
        .unwrap();
        store.commit(&batch, Durability::Relaxed).unwrap();
        assert!(store.choose_job(Chosen::Flush(0)));
        settle(&mut store, &volume).unwrap();
        let run = &store.runs[0];
        let header = format::header(3).len();
        let metadata = {
            let files = volume.files.borrow();
            let bytes = &files[&run.file.number];
            [
                &bytes[..header],
                &bytes[header + run.data_bytes() as usize..],
            ]
            .concat()
        };
        drop(store);
        let mut store = directory.open(path, 2).unwrap();
        assert_eq!(
            store.get(changed),
            Ok(Some(vec![41; 300 + MAX_KEY_BYTES - changed.len()]))
        );
        let deletes = Batch::new((0..5).map(|row| Operation::Delete(key(row)))).unwrap();
        store.commit(&deletes, Durability::Relaxed).unwrap();
        assert!(store.choose_job(Chosen::Flush(1)));
        settle(&mut store, &volume).unwrap();
        let blocks = store.runs[0].blocks(&mut volume.clone());
        assert_eq!(&blocks[0].0, changed);
        metadata
    });
    assert_eq!(metadata[0], metadata[1]);
    println!(
        "identical header, footer and entire index conceal {excess} B of potential separator keys"
    );
}
