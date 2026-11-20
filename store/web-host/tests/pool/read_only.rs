//! A store that is only read (INTERFACE.md, "The files"). An open takes no pool step, so
//! a finished file an open finds stays held until an accepted commit or maintenance call
//! takes it back, the worker's own after a rest among them. A store opened, read and
//! closed inside that rest, again and again, keeps the file: `space` counts it as
//! reclaimable, and nothing grows, at 8 opens as at 64.
use super::pool::{Seed, PIECE};
use super::rig::Rig;
use super::{put, rows};
use exact_store_api::{Durability, Store};
use exact_store_faults::Files;
use exact_store_files::{FileInventory, FileRequests};

/// The files of a worker that ended between a publish and the take-back its reply would
/// have made: a store of one run, and the log that run was flushed from.
fn unreclaimed() -> Files {
    let rig = Rig::new(Files::default(), PIECE, Seed::Sound);
    let mut store = rig.open_in(&rig.rewriting(4096), 1).unwrap();
    for key in 0..16 {
        store.commit(&put(key), Durability::Strict).unwrap();
    }
    let mut frozen = false;
    while store.store.finished().is_empty() {
        // No reply takes a step once the log is frozen: the worker is gone before the
        // step that would take the frozen log back.
        frozen |= rig.trace.borrow().manifest_logs == 2;
        rig.steps.set((0, usize::from(!frozen)));
        assert_eq!(store.maintain(), Ok(true));
    }
    Files::from_image(rig.disk.crash().resolve("-").unwrap())
}

/// Opens, reads and closes the store `opens` times, each in a new worker whose open takes
/// `steps` pool steps, then makes one maintenance call. Returns the bytes `space` counted
/// as reclaimable at each open's end, and after the call.
fn only_read(opens: usize, steps: usize) -> Result<(u64, u64), String> {
    let disk = unreclaimed();
    let mut seen = None;
    for open in 1..=opens + 1 {
        let rig = Rig::new(disk.clone(), PIECE, Seed::Sound);
        rig.steps.set((steps, 1));
        let mut store = rig.open(1).map_err(|failure| failure.refusal.to_string())?;
        let space = store.space().unwrap();
        let (calls, held) = (rig.calls(), rig.pool.present());
        let found = (rows(&store).len(), space, calls, held.clone());
        if space.reclaimable == 0 {
            return Err(format!("open {open} left no finished file: {held:?}"));
        }
        if *seen.get_or_insert(found.clone()) != found {
            return Err(format!(
                "open {open} found {found:?}, and the first {seen:?}"
            ));
        }
        if open <= opens {
            continue;
        }
        // The call a rest makes, or the first a caller's `maintain` is: after the writer
        // check, the take-back's truncate and flush, and no write.
        let more = store.maintain();
        let after = rig.calls();
        let step = [
            after.lengths - calls.lengths,
            after.reads - calls.reads,
            after.writes - calls.writes,
            after.trims - calls.trims,
            after.flushes - calls.flushes,
        ];
        let left = store.space().unwrap();
        println!(
            "a store only read: {opens} opens of {} file calls each ({calls:?}), {} bytes held and {} of them reclaimable at each; the first maintenance call made {step:?} and left {} held",
            calls.total(), space.disk, space.reclaimable, left.disk
        );
        if (more.clone(), &step[2..], left.reclaimable) != (Ok(true), &[0, 1, 1], 0)
            || rig.pool.present().len() != held.len() - 1
        {
            return Err(format!(
                "the first call after {opens} opens answered {more:?} in {step:?} and left {left:?}"
            ));
        }
        return Ok((space.reclaimable, left.reclaimable));
    }
    unreachable!()
}

#[test]
fn a_store_only_read_keeps_its_finished_file_and_grows_nothing() {
    let few = only_read(8, 0).unwrap();
    assert_eq!(only_read(64, 0), Ok(few));
}

#[test]
fn seeded_worker_whose_open_takes_a_pool_step_is_refused() {
    let finding = only_read(8, 1).unwrap_err();
    assert_eq!(finding, "open 1 left no finished file: [0, 1, 3, 4, 5]");
}
