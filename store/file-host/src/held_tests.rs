//! A native hold is a refusal before the log, even with a strict floor pending.
use super::*;
use exact_store_api::Operation;
use std::{collections::BTreeMap, fs, path::PathBuf};

fn row(key: u8, bytes: usize) -> Batch {
    Batch::new([Operation::Put(vec![key], vec![key; bytes])]).unwrap()
}

fn image(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            (path.clone(), fs::read(path).unwrap())
        })
        .collect()
}

#[derive(Clone, Copy)]
enum Seed {
    Sound,
    Wait,
    Append,
    Admit,
    Unpaid,
}

fn held(seed: Seed) -> Result<(), &'static str> {
    let root = tempfile::tempdir().unwrap();
    let directory = NativeDirectory::new(1, Options::default());
    let mut writer = directory.create(root.path(), 1, 1).unwrap();
    let active = directory.active(root.path()).unwrap();
    let large = row(1, 2_300_000);
    writer.commit(&large, Durability::Strict).unwrap();
    let next = row(2, 65_536);
    let before = image(&active);
    let start = writer.store.written().maintained;
    for attempt in 0..128 {
        if matches!(seed, Seed::Wait) {
            writer.waiting(65_549).unwrap();
        }
        if attempt == 8 && matches!(seed, Seed::Admit) {
            *writer.debt.get_mut() = Debt::default();
        }
        let reply = writer.commit(&next, Durability::Relaxed);
        if writer.store.written().maintained != start || writer.slices.get() != 0 {
            return Err("a commit ran maintenance");
        }
        if reply != Err(Refusal::Busy) {
            return Err("a retry escaped the hold without maintenance");
        }
        if attempt == 0 {
            if matches!(seed, Seed::Append) {
                writer
                    .store
                    .commit(&row(2, 4_083), Durability::Relaxed)
                    .unwrap();
            }
            if image(&active) != before {
                return Err("a held commit changed the partition bytes");
            }
        }
        assert!(writer.commit_held(65_549, 1));
    }
    assert_eq!(image(&active), before);
    assert_eq!(writer.get(&[2]).unwrap(), None);
    writer.commit(&row(3, 4_083), Durability::Strict).unwrap();
    assert!(writer.commit_held(65_537, 1));
    // No replay refusal has charged a flush. Light commits leave the captured
    // figure alone. Every slice pays at least one unit or reaches rest.
    let bound = writer.debt.borrow().waited().div_ceil(pool::UNIT as u64) + 1;
    let mut calls = 0;
    while writer.commit_held(65_549, 1) {
        calls += 1;
        if calls > bound {
            return Err("held bulk exceeded its slice bound");
        }
        if matches!(seed, Seed::Unpaid) {
            // Run the real slice but discard its payment.
            let unpaid = writer.debt.take();
            writer.maintain().unwrap();
            writer.debt.replace(unpaid);
        } else {
            writer.maintain().unwrap();
        }
    }
    writer.commit(&next, Durability::Relaxed).unwrap();
    assert_eq!(writer.get(&[2]).unwrap(), Some(vec![2; 65_536]));
    Ok(())
}

#[test]
fn native_commit_yields_with_the_partition_unchanged() {
    held(Seed::Sound).unwrap();
}

#[test]
fn native_hold_refuses_each_mutation() {
    for (seed, reason) in [
        (Seed::Wait, "a commit ran maintenance"),
        (Seed::Append, "a held commit changed the partition bytes"),
        (Seed::Unpaid, "held bulk exceeded its slice bound"),
        (Seed::Admit, "a retry escaped the hold without maintenance"),
    ] {
        assert_eq!(held(seed), Err(reason));
        println!("{reason}");
    }
}

#[test]
fn replay_refusal_does_not_seal_the_preceding_strict_group() {
    let root = tempfile::tempdir().unwrap();
    let directory = NativeDirectory::new(1, Options::default());
    let mut writer = directory.create(root.path(), 1, 1).unwrap();
    while writer.maintain().unwrap() {}
    writer
        .commit(&row(1, 128 << 10), Durability::Strict)
        .unwrap();
    let active = directory.active(root.path()).unwrap();
    let before = image(&active);
    let batch = row(2, 3_050_000);
    assert!(!writer.commit_held(0, 0));
    writer.take_io();
    assert_eq!(
        writer.commit(&batch, Durability::Relaxed),
        Err(Refusal::Busy)
    );
    assert_eq!(writer.take_io().maintenance_slices, 0);
    assert_eq!(image(&active), before);
    assert_eq!(writer.get(&[2]).unwrap(), None);
}

#[test]
fn native_light_edit_passes_bulk_without_a_slice() {
    for bytes in [128 << 10, 1 << 20] {
        let root = tempfile::tempdir().unwrap();
        let directory = NativeDirectory::new(1, Options::default());
        let mut writer = directory.create(root.path(), 1, 1).unwrap();
        writer.commit(&row(1, bytes), Durability::Relaxed).unwrap();
        let page = row(2, 3_300_000);
        assert_eq!(
            writer.commit(&page, Durability::Relaxed),
            Err(Refusal::Busy)
        );
        writer.take_io();
        assert!(!writer.commit_held(65_536, 32));
        assert!(writer.commit_held(65_537, 32));
        assert!(writer.commit_held(65_536, 33));
        let many = Batch::new((3..=35).map(|key| Operation::Put(vec![key], vec![key]))).unwrap();
        assert_eq!(
            writer.commit(&many, Durability::Strict),
            Err(Refusal::Busy),
            "33 entries bypassed the debt"
        );
        assert_eq!(
            writer.commit(&row(1, 16_384), Durability::Strict),
            Ok(()),
            "16 KiB edit waited behind the held bulk page"
        );
        let io = writer.take_io();
        assert_eq!(
            (
                io.maintenance_slices,
                io.sync_calls,
                io.renames,
                io.directory_syncs
            ),
            (0, 1, 0, 0)
        );
    }
}
