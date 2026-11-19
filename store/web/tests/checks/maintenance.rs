use super::*;
use exact_store_api::Operation;

fn cycle(defect: Defect) -> Result<usize, &'static str> {
    let dir = Path::new("");
    let host = TestHost {
        fixed_inventory: true,
        ..TestHost::default()
    };
    let directory = directory(host, defect);
    let disk = directory.prepare(dir);
    let mut store = directory.inner.open(dir, 1).unwrap();
    let batch = Batch::new([Operation::Put(vec![7], vec![42; 300_000])]).unwrap();
    store.commit(&batch, Durability::Strict).unwrap();
    assert_eq!(store.needed(), [3, 4]);
    let before = disk.crash();
    assert_eq!(store.maintain(), Ok(true));
    assert_eq!(disk.crash(), before);

    let mut previous = Vec::new();
    let mut slices = 0;
    loop {
        let before = directory.host.counts.get().written_bytes;
        let owed = store.maintain().unwrap();
        let written = directory.host.counts.get().written_bytes - before;
        if written > directory.options.slice_bytes as u64 + format::UNIT {
            return Err("maintenance exceeded its byte slice");
        }
        for file in std::mem::replace(&mut previous, store.needed().to_vec()) {
            if !disk.present().contains(&file) {
                disk.create(file).unwrap();
            }
        }
        slices += 1;
        if slices > 16 {
            return Err("maintenance ignored an opened handle");
        }
        if !owed {
            break;
        }
    }
    assert!(slices > 1);
    assert_eq!(store.finished(), [2]);
    assert_eq!(store.get(&[7]), Ok(Some(vec![42; 300_000])));
    directory.close(store).unwrap();
    assert_eq!(
        directory.open(dir, 1).unwrap().get(&[7]),
        Ok(Some(vec![42; 300_000]))
    );
    Ok(slices)
}

#[test]
fn freeze_waits_for_the_host_and_rewrite_publishes_a_run() {
    println!("late host: {} slices", cycle(Defect::None).unwrap());
}

#[test]
fn seeded_oversize_slice() {
    assert_eq!(
        cycle(Defect::OversizeSlice),
        Err("maintenance exceeded its byte slice")
    );
}

fn allowance_check(defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let driver = directory(TestHost::default(), defect);
    driver.host.allowance.set(Some(24_000));
    let mut store = driver.open(dir, 1).unwrap();
    let disk = driver.prepare(dir);
    let before = disk.crash();
    let calls = driver.host.counts.get();
    let full = Batch::new([Operation::Put(vec![7], vec![42; 20_000])]).unwrap();
    if store.commit(&full, Durability::Strict) != Err(Refusal::Full) {
        return Err("commit ignored the rewrite allowance");
    }
    assert_eq!(disk.crash(), before);
    assert_eq!(driver.host.counts.get().writes, calls.writes);
    assert_eq!(store.get(&[7]), Ok(None));
    let small = Batch::new([Operation::Put(vec![7], vec![42])]).unwrap();
    assert_eq!(store.commit(&small, Durability::Strict), Ok(()));
    assert_eq!(store.get(&[7]), Ok(Some(vec![42])));
    Ok(())
}

#[test]
fn an_unserved_host_defers_only_after_the_backpressure_bound() {
    let dir = Path::new("");
    let mut driver = Driver::new(TestHost::default());
    driver.inner.options.backpressure_bytes = exact_store_api::MAX_BATCH_BYTES as u64 + 1;
    let disk = driver.prepare(dir);
    let mut store = driver.inner.open(dir, 1).unwrap();
    for key in [1, 2] {
        let batch = Batch::new([Operation::Put(vec![key], vec![key; 2_100_000])]).unwrap();
        store.commit(&batch, Durability::Strict).unwrap();
    }
    let pending = Batch::new([Operation::Put(vec![3], vec![3])]).unwrap();
    let before = disk.crash();
    assert_eq!(store.maintain(), Ok(true));
    assert_eq!(
        store.commit(&pending, Durability::Strict),
        Err(Refusal::Busy)
    );
    assert_eq!(disk.crash(), before);
    assert_eq!(store.get(&[3]), Ok(None));
    assert_eq!(store.backpressure_count(), 0);

    serve(&disk, &store, true);
    assert_eq!(store.commit(&pending, Durability::Strict), Ok(()));
    assert_eq!(store.backpressure_count(), 1);
    assert_eq!(store.get(&[2]), Ok(Some(vec![2; 2_100_000])));
    assert_eq!(store.get(&[3]), Ok(Some(vec![3])));
    driver.close(store).unwrap();
    assert_eq!(
        driver.open(dir, 1).unwrap().get(&[1]),
        Ok(Some(vec![1; 2_100_000]))
    );
}

fn below_bound(defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let mut driver = directory(TestHost::default(), defect);
    driver.inner.options.rewrite_floor = 1;
    let disk = driver.prepare(dir);
    let mut store = driver.inner.open(dir, 1).unwrap();
    store.commit(&Batch::default(), Durability::Strict).unwrap();
    serve(&disk, &store, true);
    let before = driver.host.counts.get().total();
    store.commit(&Batch::default(), Durability::Strict).unwrap();
    if driver.host.counts.get().total() - before != 6 {
        return Err("below-bound commit made maintenance file calls");
    }
    Ok(())
}

#[test]
fn seeded_below_bound_maintenance() {
    assert_eq!(below_bound(Defect::None), Ok(()));
    assert_eq!(
        below_bound(Defect::BelowBoundMaintenance),
        Err("below-bound commit made maintenance file calls")
    );
}

#[test]
fn allowance_refuses_a_batch_before_its_first_write() {
    assert_eq!(allowance_check(Defect::None), Ok(()));
}

#[test]
fn seeded_ignored_rewrite_allowance() {
    assert_eq!(
        allowance_check(Defect::IgnoreAllowance),
        Err("commit ignored the rewrite allowance")
    );
}

#[test]
fn constructor_accepts_a_byte_budget_and_checks_its_limits() {
    let host = || TestHost::default();
    let mut options = Options {
        slice_bytes: 132,
        ..Options::default()
    };
    assert!(WebDirectory::with_options(host(), options).is_ok());
    options.slice_bytes = 131;
    assert!(matches!(
        WebDirectory::with_options(host(), options),
        Err(Refusal::HostFailure(_))
    ));
    options.slice_bytes = 132;
    options.backpressure_bytes = exact_store_api::MAX_BATCH_BYTES as u64;
    assert!(matches!(
        WebDirectory::with_options(host(), options),
        Err(Refusal::HostFailure(_))
    ));
}

#[test]
fn seeded_readiness_from_open_inventory() {
    assert_eq!(
        cycle(Defect::InventoryReadiness),
        Err("maintenance ignored an opened handle")
    );
}
