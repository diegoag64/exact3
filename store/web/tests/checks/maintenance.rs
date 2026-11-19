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
        if slices > 32 {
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
    driver.inner = driver.inner.with_commit_slice_limit(256);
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

fn removed_file_check(defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let driver = directory(
        TestHost {
            fixed_inventory: true,
            ..TestHost::default()
        },
        defect,
    );
    let mut disk = driver.prepare(dir);
    driver.close(driver.open(dir, 1).unwrap()).unwrap();
    disk.create(8).unwrap();
    disk.write(8, 0, &[0; 24_000]).unwrap();
    driver.host.allowance.set(Some(24_000));

    let mut store = driver.open(dir, 1).unwrap();
    assert_eq!(store.finished(), [8]);
    assert_eq!(disk.len(8), Err(FileRefusal::NotFound));
    let actual = disk
        .present()
        .into_iter()
        .map(|file| disk.len(file).unwrap())
        .sum();
    if store.space().map(|space| (space.disk, space.reclaimable)) != Ok((actual, 0)) {
        return Err("space counted a removed file from the open inventory");
    }
    let batch = Batch::new([Operation::Put(vec![7], vec![42])]).unwrap();
    if store.commit(&batch, Durability::Strict) != Ok(()) {
        return Err("allowance counted a removed file from the open inventory");
    }
    assert_eq!(store.get(&[7]), Ok(Some(vec![42])));
    Ok(())
}

#[test]
fn removed_files_do_not_count_against_space_or_allowance() {
    assert_eq!(removed_file_check(Defect::None), Ok(()));
}

#[test]
fn seeded_removed_files_still_count() {
    for (defect, reason) in [
        (
            Defect::StaleSpace,
            "space counted a removed file from the open inventory",
        ),
        (
            Defect::StaleQuota,
            "allowance counted a removed file from the open inventory",
        ),
    ] {
        assert_eq!(removed_file_check(defect), Err(reason));
        println!("{reason}");
    }
}

const WIDE_RESERVATION: &str =
    "reservation used the interface key limit instead of the retained keys";
const STALE_ALLOWANCE: &str = "commit ignored a higher allowance after open";
const DELETE_RESERVATION: &str = "a delete with room for its log record was refused";

fn reservation_with_a_run(defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let driver = directory(TestHost::default(), defect);
    let disk = driver.prepare(dir);
    let mut store = driver.inner.open(dir, 1).unwrap();
    for start in (0..8_000u32).step_by(1000) {
        let batch = Batch::new((start..start + 1000).map(|i| {
            let mut key = i.to_be_bytes().to_vec();
            key.resize(40, 0);
            Operation::Put(key, vec![42; 300])
        }))
        .unwrap();
        store.commit(&batch, Durability::Relaxed).unwrap();
    }
    loop {
        serve(&disk, &store, true);
        if !store.maintain().unwrap() {
            serve(&disk, &store, true);
            break;
        }
    }
    let run = store.state.run.unwrap();
    driver.close(store).unwrap();
    driver.host.allowance.set(Some(2 * run.length + 125_000));
    let mut store = driver.inner.open(dir, 2).unwrap();
    let batch = Batch::new([Operation::Put(vec![0; 40], vec![43; 300])]).unwrap();
    if store.commit(&batch, Durability::Strict) != Ok(()) {
        return Err(WIDE_RESERVATION);
    }
    assert_eq!(store.get(&[0; 40]), Ok(Some(vec![43; 300])));
    Ok(())
}

fn delete_with_only_log_space(defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let driver = directory(TestHost::default(), defect);
    let mut store = driver.open(dir, 1).unwrap();
    store
        .commit(
            &Batch::new([Operation::Put(vec![7], vec![42; 30_000])]).unwrap(),
            Durability::Strict,
        )
        .unwrap();
    driver.close(store).unwrap();
    driver.host.allowance.set(Some(0));
    let mut store = driver.open(dir, 1).unwrap();
    let disk = driver.prepare(dir);
    let batch = Batch::new([Operation::Delete(vec![7])]).unwrap();
    let record_end = store.space().unwrap().disk + 39;
    driver.host.allowance.set(Some(record_end - 1));
    let before = disk.crash();
    assert_eq!(store.commit(&batch, Durability::Strict), Err(Refusal::Full));
    assert_eq!(disk.crash(), before);
    assert_eq!(store.get(&[7]), Ok(Some(vec![42; 30_000])));
    driver.host.allowance.set(Some(record_end));
    if store.commit(&batch, Durability::Strict) != Ok(()) {
        return Err(DELETE_RESERVATION);
    }
    assert_eq!(store.space().unwrap().disk, record_end);
    assert_eq!(store.get(&[7]), Ok(None));
    driver.close(store).unwrap();
    assert_eq!(driver.open(dir, 1).unwrap().get(&[7]), Ok(None));
    Ok(())
}

fn allowance_changes_after_open(defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let driver = directory(TestHost::default(), defect);
    driver.host.allowance.set(Some(1));
    let mut store = driver.open(dir, 1).unwrap();
    let batch = Batch::new([Operation::Put(vec![7], vec![42])]).unwrap();
    assert_eq!(store.commit(&batch, Durability::Strict), Err(Refusal::Full));
    driver.host.allowance.set(Some(24_000));
    if store.commit(&batch, Durability::Strict) != Ok(()) {
        return Err(STALE_ALLOWANCE);
    }
    Ok(())
}

#[test]
fn quota_uses_retained_key_lengths() {
    assert_eq!(reservation_with_a_run(Defect::None), Ok(()));
}

#[test]
fn quota_admits_a_delete_with_room_for_its_log_record() {
    assert_eq!(delete_with_only_log_space(Defect::None), Ok(()));
}

#[test]
fn quota_asks_again_before_refusing_full() {
    assert_eq!(allowance_changes_after_open(Defect::None), Ok(()));
}

#[test]
fn seeded_quota_reservations() {
    for (found, reason) in [
        (
            reservation_with_a_run(Defect::WideReservation),
            WIDE_RESERVATION,
        ),
        (
            delete_with_only_log_space(Defect::DeleteReservation),
            DELETE_RESERVATION,
        ),
        (
            allowance_changes_after_open(Defect::StaleAllowance),
            STALE_ALLOWANCE,
        ),
    ] {
        assert_eq!(found, Err(reason));
        println!("{reason}");
    }
}

const PADDED_TRIGGER: &str = "log padding started an ordinary rewrite before the record threshold";

fn log_record_trigger(defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let mut driver = directory(TestHost::default(), defect);
    driver.inner.options.rewrite_floor = 128;
    let disk = driver.prepare(dir);
    let mut store = driver.inner.open(dir, 1).unwrap();
    let batch = Batch::new([Operation::Put(vec![7; 4], vec![42; 16])]).unwrap();
    for _ in 0..2 {
        store.commit(&batch, Durability::Strict).unwrap();
    }
    serve(&disk, &store, true);
    if store.maintain() != Ok(false) {
        return Err(PADDED_TRIGGER);
    }
    assert!(store.state.frozen.is_none());

    // Replay must count the same 116 record bytes, even across aligned units.
    driver.close(store).unwrap();
    let mut store = driver.inner.open(dir, 1).unwrap();
    assert_eq!(store.maintain(), Ok(false));
    store.commit(&batch, Durability::Strict).unwrap();
    assert_eq!(store.maintain(), Ok(true));
    for _ in 0..20 {
        serve(&disk, &store, true);
        if !store.maintain().unwrap() {
            break;
        }
    }
    assert!(store.state.run.is_some());
    assert_eq!(store.get(&[7; 4]), Ok(Some(vec![42; 16])));
    Ok(())
}

#[test]
fn ordinary_rewrite_starts_on_record_bytes_after_replay() {
    assert_eq!(log_record_trigger(Defect::None), Ok(()));
}

#[test]
fn seeded_rewrite_starts_on_alignment_padding() {
    assert_eq!(
        log_record_trigger(Defect::PaddedTrigger),
        Err(PADDED_TRIGGER)
    );
    println!("{PADDED_TRIGGER}");
}

const UNBOUNDED_COMMIT: &str = "a pressured commit completed more than one maintenance slice";
const REPEATED_FLUSH: &str = "an empty strict commit grew an already pressured, flushed log";
const BLOCKED_FLUSH: &str = "flush-only strict commit waited for a file request";

fn pressured_commit_check(empty: bool, defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let mut driver = directory(TestHost::default(), defect);
    driver.inner.options.backpressure_bytes = exact_store_api::MAX_BATCH_BYTES as u64 + 1;
    driver.inner.options.slice_bytes = 512 * 1024;
    let disk = driver.prepare(dir);
    let mut store = driver.inner.open(dir, 1).unwrap();
    for (key, durability) in [(1, Durability::Strict), (2, Durability::Relaxed)] {
        let batch = Batch::new([Operation::Put(vec![key], vec![key; 2_100_000])]).unwrap();
        store.commit(&batch, durability).unwrap();
    }
    assert!(store.uncompacted() > store.options.backpressure_bytes);
    if empty {
        let before = driver.host.counts.get();
        if store.commit(&Batch::default(), Durability::Strict) != Ok(()) {
            return Err(BLOCKED_FLUSH);
        }
        let after = driver.host.counts.get();
        assert_eq!(
            (
                after.total() - before.total(),
                after.flushes - before.flushes
            ),
            (6, 1)
        );
        assert_eq!(store.needed(), [3, 4]);
        assert_eq!(store.backpressure_count(), 0);
        let flushed = disk.crash();
        store.commit(&Batch::default(), Durability::Strict).unwrap();
        if disk.crash() != flushed {
            return Err(REPEATED_FLUSH);
        }
        let durable = Driver::new(TestHost::with_disk(Files::from_image(
            disk.crash().resolve("-").unwrap(),
        )));
        assert_eq!(
            durable.open(dir, 1).unwrap().get(&[2]),
            Ok(Some(vec![2; 2_100_000]))
        );
    } else {
        serve(&disk, &store, true);
        let batch = Batch::new([Operation::Put(vec![3], vec![3])]).unwrap();
        let before = driver.host.counts.get();
        if store.commit(&batch, Durability::Strict) != Err(Refusal::Busy) {
            return Err(UNBOUNDED_COMMIT);
        }
        let after = driver.host.counts.get();
        assert!(
            after.written_bytes - before.written_bytes <= format::UNIT + manifest::MAX_BYTES as u64
        );
        assert_eq!(store.get(&[3]), Ok(None));
        assert_eq!(store.backpressure_count(), 0);
        for _ in 0..64 {
            serve(&disk, &store, true);
            if !store.maintain().unwrap() {
                break;
            }
        }
        assert_eq!(store.commit(&batch, Durability::Strict), Ok(()));
        assert_eq!(store.get(&[3]), Ok(Some(vec![3])));
    }
    Ok(())
}

#[test]
fn pressure_limits_inline_maintenance_to_one_default_slice() {
    assert_eq!(pressured_commit_check(false, Defect::None), Ok(()));
}

#[test]
fn strict_empty_commit_flushes_relaxed_edits_while_a_file_is_unserved() {
    assert_eq!(pressured_commit_check(true, Defect::None), Ok(()));
}

#[test]
fn seeded_unbounded_commit_and_blocked_flush() {
    for (empty, defect, reason) in [
        (false, Defect::UnboundedCommit, UNBOUNDED_COMMIT),
        (true, Defect::BlockFlushOnly, BLOCKED_FLUSH),
        (true, Defect::RepeatPressureFlush, REPEATED_FLUSH),
    ] {
        assert_eq!(pressured_commit_check(empty, defect), Err(reason));
        println!("{reason}");
    }
}

#[test]
fn callers_can_leave_all_slices_to_maintenance() {
    let dir = Path::new("");
    let mut driver = Driver::new(TestHost::default());
    driver.inner = driver.inner.with_commit_slice_limit(0);
    driver.inner.options.backpressure_bytes = exact_store_api::MAX_BATCH_BYTES as u64 + 1;
    let disk = driver.prepare(dir);
    let mut store = driver.inner.open(dir, 1).unwrap();
    for key in [1, 2] {
        let batch = Batch::new([Operation::Put(vec![key], vec![key; 2_100_000])]).unwrap();
        store.commit(&batch, Durability::Strict).unwrap();
    }
    serve(&disk, &store, true);
    let before = disk.crash();
    let batch = Batch::new([Operation::Put(vec![3], vec![3])]).unwrap();
    assert_eq!(store.commit(&batch, Durability::Strict), Err(Refusal::Busy));
    assert_eq!(disk.crash(), before);
    assert_eq!(store.get(&[3]), Ok(None));
}

const STALE_CUT: &str = "the freeze published a log for an older cut";

fn freeze_between_commits(defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let mut driver = directory(TestHost::default(), defect);
    driver.inner.options.rewrite_floor = 1;
    let mut disk = driver.prepare(dir);
    let mut store = driver.inner.open(dir, 1).unwrap();
    let original = store.state;
    let row = |key| Batch::new([Operation::Put(vec![key], vec![key])]).unwrap();
    store.commit(&row(1), Durability::Strict).unwrap();
    serve(&disk, &store, true);
    assert_eq!(store.maintain(), Ok(true));
    assert!(store.prepared_log.is_some());
    assert_eq!(manifest::latest(&mut disk).unwrap().unwrap().1, original);
    store.commit(&row(2), Durability::Relaxed).unwrap();
    assert_eq!(store.maintain(), Ok(true)); // Certifies the old log through row 2.
    store.commit(&Batch::default(), Durability::Strict).unwrap();
    assert_eq!(store.maintain(), Ok(true)); // Prepares the log for the later cut.
    if store.state != original {
        return Err(STALE_CUT);
    }
    let before = Driver::new(TestHost::with_disk(Files::from_image(
        disk.crash().resolve("-").unwrap(),
    )));
    let old = before.open(dir, 1).unwrap();
    assert_eq!(old.state.log, original.log);
    assert_eq!(old.get(&[2]), Ok(Some(vec![2])));
    assert_eq!(store.maintain(), Ok(true)); // Publishes the fresh log.
    assert_eq!(store.state.frozen, original.log);
    let after = Driver::new(TestHost::with_disk(Files::from_image(
        disk.crash().resolve("-").unwrap(),
    )));
    let reopened = after.open(dir, 1).unwrap();
    assert_eq!(reopened.state, store.state);
    assert_eq!(reopened.get(&[1]), Ok(Some(vec![1])));
    assert_eq!(reopened.get(&[2]), Ok(Some(vec![2])));
    store.commit(&row(3), Durability::Strict).unwrap();
    assert_eq!(store.get(&[3]), Ok(Some(vec![3])));
    Ok(())
}

#[test]
fn freeze_keeps_commits_that_move_its_cut_between_slices() {
    assert_eq!(freeze_between_commits(Defect::None), Ok(()));
}

#[test]
fn seeded_freeze_publishes_a_log_for_an_old_cut() {
    assert_eq!(
        freeze_between_commits(Defect::StalePreparedLog),
        Err(STALE_CUT)
    );
    println!("{STALE_CUT}");
}
