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
    Append,
    NoNeed,
}

/// A bulk page that fits only into empty logs, refused beside a log below the freeze
/// watermark: each refusal leaves the partition as it was and runs no maintenance, and
/// the worker's slices for its recorded need admit it within a freeze and a flush.
fn held(seed: Seed) -> Result<(), &'static str> {
    let root = tempfile::tempdir().unwrap();
    let directory = NativeDirectory::new(1, Options::default());
    let mut writer = directory.create(root.path(), 1, 1).unwrap();
    while writer.maintain().unwrap() {}
    if matches!(seed, Seed::NoNeed) {
        writer.seed_service(ServiceSeed::NoNeed);
    }
    let small = 900_000;
    writer.commit(&row(1, small), Durability::Strict).unwrap();
    while writer.maintain().unwrap() {}
    let active = directory.active(root.path()).unwrap();
    let next = row(2, 3_300_000);
    let before = image(&active);
    let start = writer.store.written().maintained;
    writer.take_io();
    for attempt in 0..128 {
        let reply = writer.commit(&next, Durability::Relaxed);
        if writer.store.written().maintained != start || writer.slices.get() != 0 {
            return Err("a commit ran maintenance");
        }
        if reply != Err(Refusal::Busy) {
            return Err("a page beside a nonempty log was admitted");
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
        assert!(writer.commit_held(3_300_013, 1));
    }
    assert_eq!(image(&active), before);
    assert_eq!(writer.get(&[2]).unwrap(), None);
    // A freeze, the flush of a small log in parts and its publication.
    let bound = 2 * (small + 4096).div_ceil(Options::default().slice_bytes) as u64 + 8;
    let mut calls = 0;
    while writer.commit_held(3_300_013, 1) {
        calls += 1;
        if calls > bound {
            return Err("held bulk exceeded its slice bound");
        }
        writer.maintain().unwrap();
    }
    writer.commit(&next, Durability::Relaxed).unwrap();
    assert_eq!(writer.get(&[2]).unwrap(), Some(vec![2; 3_300_000]));
    Ok(())
}

#[test]
fn native_commit_yields_with_the_partition_unchanged() {
    held(Seed::Sound).unwrap();
}

#[test]
fn native_hold_refuses_each_mutation() {
    for (seed, reason) in [
        (Seed::Append, "a held commit changed the partition bytes"),
        (Seed::NoNeed, "held bulk exceeded its slice bound"),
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
    let batch = row(2, 4_050_000);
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
        let page = row(2, 4_050_000);
        assert_eq!(
            writer.commit(&page, Durability::Relaxed),
            Err(Refusal::Busy)
        );
        writer.take_io();
        assert!(!writer.commit_held(65_536, 32));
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

#[test]
fn a_light_request_is_32_entries_and_65_536_request_bytes() {
    let light = |bytes, entries| debt::Request { bytes, entries }.light();
    assert!(light(65_536, 32));
    assert!(!light(65_537, 32));
    assert!(!light(65_536, 33));
}
