//! The pool's record of what each pool file holds (LLP 1172.026.004.000 §1). After every
//! call that can change a pool file's length, or fail after one did, the record is the
//! file's length or the file's unsure bit is set. The store's room and its `space` are
//! answered from these records, so a record of bytes that are gone refuses a commit that
//! fits. Each path that changes a length has a refusal here and a seeded pool refused.
use super::pool::{Asked, Seed, PIECE, UNIT};
use super::rig::Rig;
use exact_store_api::{Batch, Durability, Operation, Refusal, Store};
use exact_store_faults::{Files, Image};
use exact_store_files::{FileInventory, FileLayer, Refusal as FileRefusal};
use std::rc::Rc;

/// Each pool file's length against the pool's record of it. Asks the disk, so a refusal
/// set by call number is set before this.
fn records(rig: &Rig, when: &str) -> Result<(), String> {
    let mut disk = rig.disk.clone();
    for (slot, record) in rig.pool.records().into_iter().enumerate() {
        let real = disk.len(2 + slot as u32).unwrap_or(0);
        if record.is_some_and(|record| record != real) {
            return Err(format!(
                "{when} pool file {slot} holds {real} bytes and its record is {record:?}"
            ));
        }
    }
    Ok(())
}

/// The numbered bytes the fixed names hold: a pool file's less its unit.
fn numbered(rig: &Rig) -> u64 {
    let mut disk = rig.disk.clone();
    let held =
        |file: u32, length: u64| length.saturating_sub(if file > 1 { UNIT as u64 } else { 0 });
    let present = disk.present();
    present
        .into_iter()
        .map(|file| held(file, disk.len(file).unwrap()))
        .sum()
}

/// What the origin states: it holds the store and one more row only once the bytes of
/// the frozen log, 2 MiB, are free.
const ALLOWANCE: u64 = 5 << 20;

/// A store of 32 rows of 64 KiB whose frozen log is retired by a flush, with the flush of
/// that log's take-back refused once. Returns the raw call that flush was when `refuse`
/// is none, and otherwise what the pool and the store then got wrong.
fn retired(seed: Seed, refuse: Option<u64>) -> Result<u64, String> {
    let rig = Rig::new(Files::default(), PIECE, seed);
    rig.allowance.set(Some(ALLOWANCE));
    rig.retried.set(Some(0));
    if let Some(call) = refuse {
        rig.disk.fail_at(call as usize, FileRefusal::NoSpace);
    }
    let mut store = rig.open(1).map_err(|failure| failure.refusal.to_string())?;
    for key in 0..32 {
        let row = Batch::new([Operation::Put(vec![key], vec![key; 65_536])]).unwrap();
        store
            .commit(&row, Durability::Strict)
            .map_err(|refusal| format!("row {key} was refused: {refusal}"))?;
    }
    loop {
        let before = rig.calls();
        let more = store
            .maintain()
            .map_err(|refusal| format!("maintenance was refused: {refusal}"))?;
        // A take-back's truncate and flush are the last two calls of the reply that takes it.
        if rig.calls().trims > before.trims {
            match refuse {
                None => return Ok(rig.calls().total()),
                Some(_) if rig.retried.get() == Some(1) => break,
                Some(_) => {}
            }
        }
        if !more {
            return Err("no take-back's flush was refused".into());
        }
    }
    // Every finding is reported: the record, what `space` says and what the commit is told.
    let mut findings = Vec::new();
    let held = rig.pool.present().len();
    findings.extend(records(&rig, "after a take-back whose flush was refused").err());
    let (space, real) = (store.space().unwrap(), numbered(&rig));
    if (space.disk, space.reclaimable) != (real, 0) {
        findings.push(format!(
            "space reports {} bytes, {} of them reclaimable, where the files hold {real}",
            space.disk, space.reclaimable
        ));
    }
    let before = rig.calls();
    let row = Batch::new([Operation::Put(vec![200], vec![200; 300])]).unwrap();
    let commit = store.commit(&row, Durability::Strict);
    // The commit's flush of the log, and the take-back's made again.
    let (flushes, left) = (
        rig.calls().flushes - before.flushes,
        rig.pool.present().len(),
    );
    if (commit.clone(), flushes, left, rig.retried.get()) != (Ok(()), 2, held - 1, Some(1)) {
        findings.push(format!(
            "a commit that fits in the freed bytes was answered {commit:?}, with {flushes} flushes, and left {left} of {held} files"
        ));
    }
    findings.extend(records(&rig, "after the take-back made again").err());
    if findings.is_empty() {
        return Ok(0);
    }
    Err(findings.join("; "))
}

fn taken_back(seed: Seed) -> Result<(), String> {
    let flush = retired(seed, None)?;
    retired(seed, Some(flush)).map(drop)
}

#[test]
fn a_take_back_whose_flush_is_refused_frees_its_bytes() {
    assert_eq!(taken_back(Seed::Sound), Ok(()));
}

#[test]
fn seeded_pool_that_records_a_take_back_after_its_flush_is_refused() {
    let finding = taken_back(Seed::LengthAfterFlush).unwrap_err();
    let expected = [
        "after a take-back whose flush was refused pool file 0 holds 0 bytes and its record is Some(2232487)",
        "space reports 4331411 bytes, 2228391 of them reclaimable, where the files hold 2103020",
        "a commit that fits in the freed bytes was answered Err(Busy), with 0 flushes, and left 7 of 7 files",
        "after the take-back made again pool file 0 holds 0 bytes and its record is Some(2232487)",
    ];
    assert_eq!(finding, expected.join("; "));
}

/// A pool of one file, which holds `bytes`, and the hand-out of file 5 in it with raw
/// call `refuse` refused: a step that is refused, then steps to the hand-out's end, with
/// the records read after each. Returns the steps taken.
fn handed_out(seed: Seed, bytes: usize, refuse: usize) -> Result<usize, String> {
    let image = Image::from([(2, Rc::new(vec![0xaa; bytes]))]);
    let rig = Rig::new(Files::from_image(image), PIECE, seed);
    rig.pool.scan(1).unwrap();
    rig.disk.fail_at(refuse, FileRefusal::NoSpace);
    let mut asked = Asked(&[], &[5]);
    for step in 1..=4 {
        let served = rig.pool.serve(true, &mut asked, 1, |_| Ok(()));
        records(&rig, &format!("after step {step} of a hand-out,"))?;
        // The size the debt reads is the files', where every length is known.
        let known: Option<Vec<u64>> = rig.pool.records().into_iter().collect();
        if known.is_some_and(|known| rig.pool.held() != known.iter().sum::<u64>()) {
            return Err(format!("the pool holds {} bytes", rig.pool.held()));
        }
        match (step, served) {
            (1, Err(Refusal::Full)) | (_, Ok(true)) => {}
            (_, Ok(false)) if step > 1 => {
                let mut disk = rig.disk.clone();
                assert_eq!(rig.pool.present(), [0, 1, 5]);
                assert_eq!((disk.len(2), rig.pool.records()[0]), (Ok(4096), Some(4096)));
                return Ok(step);
            }
            (_, served) => return Err(format!("step {step} of a hand-out: {served:?}")),
        }
    }
    Err("the hand-out did not end".into())
}

/// The inventory is a length and a read, so a stale file's truncate is raw call 3 and
/// its flush is call 4. The flush refused, the file is empty and so is its record.
#[test]
fn a_stale_pool_file_emptied_under_a_refused_flush_is_recorded_empty() {
    assert_eq!(handed_out(Seed::Sound, 3 * UNIT, 4), Ok(3));
    // The truncate refused: the file keeps its bytes and its length is asked for.
    assert_eq!(handed_out(Seed::Sound, 3 * UNIT, 3), Ok(3));
}

#[test]
fn seeded_pool_that_records_an_emptied_file_after_its_flush_is_refused() {
    let finding = handed_out(Seed::LengthAfterFlush, 3 * UNIT, 4).unwrap_err();
    assert_eq!(
        finding,
        "after step 1 of a hand-out, pool file 0 holds 0 bytes and its record is Some(12288)"
    );
}

/// An empty pool file is one length, so the unit's write is raw call 2. Refused for
/// room, it leaves seven sectors of the unit, which no record says: the file is unsure,
/// then emptied, and the unit is written again.
#[test]
fn a_units_refused_write_leaves_a_length_that_is_not_known() {
    assert_eq!(handed_out(Seed::Sound, 0, 2), Ok(3));
}

#[test]
fn seeded_pool_that_trusts_a_length_after_a_units_refused_write_is_refused() {
    let finding = handed_out(Seed::TrustsLength, 0, 2).unwrap_err();
    assert_eq!(
        finding,
        "after step 1 of a hand-out, pool file 0 holds 3584 bytes and its record is Some(0)"
    );
}
