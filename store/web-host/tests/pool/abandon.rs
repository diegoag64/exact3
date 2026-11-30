//! An abandoned merge output whose pool hand-out failed must still be taken back so its
//! slot is emptied and reused rather than leaked for the rest of the session.
use super::pool::{Asked, Seed, FILES, PIECE, UNIT};
use super::rig::Rig;
use super::taken_back_files_are_empty;
use exact_store_api::{Batch, Durability, Operation, Refusal, Store};
use exact_store_faults::{Files, Image};
use exact_store_files::{FileInventory, FileLayer, FileRequests, Refusal as FileRefusal};
use exact_store_web::{Options, WebDirectory};
use std::collections::BTreeSet;

fn options() -> Options {
    Options {
        freeze_bytes: 2_000,
        level_bytes: 1 << 20,
        slice_bytes: 32 * 1024,
        ..Options::default()
    }
}

/// Active manifest's listed run count and every file number it names (runs and logs).
fn manifest_files(image: &Image) -> (usize, BTreeSet<u32>) {
    let word = |slot: &[u8], at: usize| u32::from_le_bytes(slot[at..at + 4].try_into().unwrap());
    let generation = |slot: &[u8]| u64::from_le_bytes(slot[16..24].try_into().unwrap());
    let slot = [0, 1]
        .into_iter()
        .filter_map(|id| image.get(&id).filter(|bytes| bytes.len() >= 40))
        .max_by_key(|bytes| generation(bytes))
        .expect("a valid manifest");
    let runs = word(slot, 36) as usize;
    let mut named = BTreeSet::new();
    for run in 0..runs {
        named.insert(word(slot, 40 + 16 * run));
    }
    let logs_at = 40 + 16 * runs;
    for log in 0..word(slot, logs_at) as usize {
        named.insert(word(slot, logs_at + 4 + 4 * log));
    }
    (runs, named)
}

/// Builds a clean image with three level-0 runs and a nonempty live log below `freeze_bytes`,
/// with no debris so the first `maintain` begins a merge on the first ahead file.
fn three_runs_owing_merge() -> Image {
    let rig = Rig::new(Files::default(), PIECE, Seed::Sound);
    let dir = WebDirectory::with_options(rig.clone(), options()).unwrap();
    let mut store = rig.open_in(&dir, 1).unwrap();
    for cycle in 0..3u8 {
        let row = Batch::new([Operation::Put(vec![cycle], vec![cycle; 3_000])]).unwrap();
        store.commit(&row, Durability::Strict).unwrap();
        if cycle < 2 {
            while store.maintain().unwrap() {}
        } else {
            loop {
                store.maintain().unwrap();
                let image = rig.disk.crash().resolve("-").unwrap();
                if manifest_files(&image).0 == 3 {
                    break;
                }
            }
        }
    }
    // Leave a small record in the live log (below freeze_bytes) so `pressed` triggers a freeze
    // that abandons the in-flight merge.
    let small = Batch::new([Operation::Put(vec![50], vec![50; 100])]).unwrap();
    store.commit(&small, Durability::Strict).unwrap();
    drop(store);
    let mut image = rig.disk.crash().resolve("-").unwrap();
    let (runs, named) = manifest_files(&image);
    assert_eq!(runs, 3);
    let mut clean = Image::new();
    for slot in [0, 1] {
        clean.insert(slot, image.remove(&slot).unwrap());
    }
    let mut next_raw = 2u32;
    for (raw, bytes) in image {
        if raw >= 2
            && bytes.len() >= UNIT
            && named.contains(&u32::from_le_bytes(bytes[12..16].try_into().unwrap()))
        {
            clean.insert(next_raw, bytes);
            next_raw += 1;
        }
    }
    assert_eq!(clean.len(), 2 + 4);
    clean
}

#[test]
fn abandoned_merge_with_failed_hand_out_reclaims_its_pool_slot() {
    let source = three_runs_owing_merge();
    // Test in both the 12-file pool and a tight 6-file pool (4 live + 2 spare).
    for pool_size in [FILES, 6] {
        // Control run: find the raw call numbers of the merge output's unit write and flush.
        let control = Rig::new(Files::from_image(source.clone()), PIECE, Seed::Sound);
        control.files.set(pool_size);
        let dir = WebDirectory::with_options(control.clone(), options()).unwrap();
        let mut store = control.open_in(&dir, 2).unwrap();
        assert_eq!(store.maintain(), Ok(true));
        let served = control.trace.borrow().served.clone();
        assert_eq!(
            served.len(),
            2,
            "expected one unit write and one flush: {served:?}"
        );
        let [write_call, flush_call] = [served[0] as usize, served[1] as usize];
        drop(store);

        for (label, fail_call) in [("write", write_call), ("flush", flush_call)] {
            let rig = Rig::new(Files::from_image(source.clone()), PIECE, Seed::Sound);
            rig.files.set(pool_size);
            rig.allowance.set(Some(60_000));
            rig.retried.set(Some(0));
            rig.disk.fail_at(fail_call, FileRefusal::NoSpace);
            let dir = WebDirectory::with_options(rig.clone(), options()).unwrap();
            let mut store = rig.open_in(&dir, 2).unwrap();
            let failed_file = store.store.needed()[0];

            // Starts merge on `failed_file`; pool hand-out fails on write (`Chosen`) or flush (`Written`).
            assert_eq!(store.maintain(), Ok(true), "{label} ({pool_size})");
            assert_eq!(rig.retried.get(), Some(1), "{label} ({pool_size})");
            assert!(!rig.pool.present().contains(&failed_file));

            // Commit a batch that fits `alone` (<= 60_000) but exceeds the allowance beside the
            // existing runs and log, so commit returns Busy and sets `pressed = true`.
            let big = Batch::new([Operation::Put(vec![99], vec![99; 20_000])]).unwrap();
            assert_eq!(
                store.commit(&big, Durability::Strict),
                Err(Refusal::Busy),
                "{label} ({pool_size})"
            );

            // Drain maintenance to idle: the merge is abandoned and its slot reclaimed.
            // In a 6-file pool (4 live + 2 spare), leaking even 1 slot permanently deadlocks
            // the 6-file flush (3 runs + frozen log + new live log + flush output).
            let mut steps = 0;
            while store.maintain().unwrap() {
                steps += 1;
                assert!(
                    steps < 200,
                    "{label} ({pool_size}): maintenance did not settle"
                );
            }
            if pool_size == FILES {
                assert_eq!(
                    rig.short.get(),
                    0,
                    "{label} ({pool_size}): pool leaked a slot and hit Busy"
                );
                assert_eq!(taken_back_files_are_empty(&rig), Ok(()), "{label}");
            }
            let mut disk = rig.disk.clone();
            let non_empty: usize = (2..2 + pool_size as u32)
                .filter(|&raw| disk.len(raw).unwrap_or(0) != 0)
                .count();
            assert_eq!(
                non_empty,
                rig.pool.present().len() - 2,
                "{label} ({pool_size})"
            );
            // Additional freeze/flush cycles must reuse slots cleanly without starving the pool.
            rig.allowance.set(Some(1 << 24));
            for extra in 0..4u8 {
                let batch =
                    Batch::new([Operation::Put(vec![100 + extra], vec![extra; 3_000])]).unwrap();
                store.commit(&batch, Durability::Strict).unwrap();
                let mut extra_steps = 0;
                while store.maintain().unwrap() {
                    extra_steps += 1;
                    assert!(
                        extra_steps < 200,
                        "{label} ({pool_size}): extra cycle {extra} stalled"
                    );
                }
            }
            if pool_size == FILES {
                assert_eq!(
                    rig.short.get(),
                    0,
                    "{label} ({pool_size}): pool starved after extra cycles"
                );
                assert_eq!(
                    taken_back_files_are_empty(&rig),
                    Ok(()),
                    "{label} after extra cycles"
                );
            }
        }
    }
}

/// Even after `finished` no longer lists an abandoned file (for example, pruned because `place`
/// saw `NotFound`), a `Chosen` or `Written` slot not in `needed` must still be reclaimed.
#[test]
fn unreferenced_in_progress_hand_out_is_reclaimed_without_finished_entry() {
    for (label, fail_call) in [("write", 2usize), ("flush", 3usize)] {
        let rig = Rig::new(Files::default(), PIECE, Seed::Sound);
        rig.pool.scan(1).unwrap();
        rig.disk.fail_at(fail_call, FileRefusal::NoSpace);
        assert_eq!(
            rig.pool.serve(true, &mut Asked(&[], &[5]), 1, |_| Ok(())),
            Err(Refusal::Full),
            "{label}"
        );
        // File 5 is no longer in `needed` and absent from `finished`; file 6 needs the sole slot.
        assert_eq!(
            rig.pool
                .serve(true, &mut Asked(&[], &[6]), usize::MAX, |_| Ok(())),
            Ok(false),
            "{label}"
        );
        assert_eq!(rig.pool.present(), [0, 1, 6], "{label}");
        assert_eq!(rig.pool.records(), [Some(UNIT as u64)], "{label}");
    }
}
