use exact_store_api::{Batch, Durability, Operation, Refusal, Store, StoreDirectory};
use exact_store_file_host::{Directory, NativeDirectory};
use std::{collections::BTreeMap, fs, path::Path};

fn row(key: &str, size: usize) -> Batch {
    Batch::new([Operation::Put(key.as_bytes().to_vec(), vec![0x61; size])]).unwrap()
}

fn image(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            for (name, bytes) in image(&entry.path()) {
                files.insert(
                    format!("{}/{name}", entry.file_name().to_string_lossy()),
                    bytes,
                );
            }
        } else {
            files.insert(
                entry.file_name().into_string().unwrap(),
                fs::read(entry.path()).unwrap(),
            );
        }
    }
    files
}

#[test]
fn final_strict_group_is_required() {
    for copy in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let host = NativeDirectory::new(7, Default::default());
        let mut writer = host
            .create(root.path(), 11, 1)
            .expect("explicit creation publishes a durable selector");
        writer
            .commit(&row("relaxed", 20), Durability::Relaxed)
            .unwrap();
        writer
            .commit(&row("strict", 20), Durability::Strict)
            .unwrap();
        drop(writer);
        let active = host.active(root.path()).unwrap();
        let log = fs::read_dir(&active)
            .unwrap()
            .map(Result::unwrap)
            .find(|e| {
                fs::read(e.path())
                    .ok()
                    .is_some_and(|b| b.get(8..12) == Some(&[2, 0, 2, 12]))
            })
            .expect("format 2 has a named log");
        let mut bytes = fs::read(log.path()).unwrap();
        let markers: Vec<_> = bytes
            .windows(6)
            .enumerate()
            .filter(|(_, b)| *b == b"strict")
            .map(|(i, _)| i)
            .collect();
        assert_eq!(
            markers.len(),
            2,
            "strict group needs its copy before the reply"
        );
        bytes[markers[usize::from(copy)]] ^= 1;
        fs::write(log.path(), bytes).unwrap();
        let exact_store_reader::Outcome::Store(r) = reference(root.path()) else {
            panic!("reader refused one damaged copy")
        };
        assert_eq!((r.last_commit, r.rows.len()), (2, 2));
        let reopened = host.open(root.path(), 2).unwrap();
        for key in ["relaxed", "strict"] {
            assert_eq!(
                reopened.get(key.as_bytes()).unwrap(),
                Some(vec![0x61; 20]),
                "damaged final group lost {key}"
            );
        }
    }
}

#[test]
fn formats_refuse_before_mutation() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    let native = NativeDirectory::new(7, Default::default());
    let legacy = Directory::default();
    drop(legacy.open(path, 1).unwrap());
    let original = image(path);
    for refusal in [
        native.open(path, 2).err(),
        native.destroy(path).err(),
        native.create(path, 11, 2).err(),
    ] {
        assert_eq!(
            refusal,
            Some(Refusal::UnsupportedFormat { version: 1 }),
            "format 2 must identify format 1"
        );
        assert_eq!(image(path), original);
    }
    let root = tempfile::tempdir().unwrap();
    drop(native.create(root.path(), 11, 1).unwrap());
    for path in [root.path().to_owned(), native.active(root.path()).unwrap()] {
        let original = image(&path);
        for refusal in [legacy.open(&path, 2).err(), legacy.destroy(&path).err()] {
            assert_eq!(refusal, Some(Refusal::UnsupportedFormat { version: 2 }));
            assert_eq!(image(&path), original);
        }
    }
}

#[test]
fn missing_files_never_create_a_partition() {
    let root = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(7, Default::default());
    assert!(host.open(root.path(), 1).is_err());
    assert!(image(root.path()).is_empty());
    drop(
        host.create(root.path(), 11, 1)
            .expect("create installs selector and slots"),
    );
    let active = host.active(root.path()).unwrap();
    let slots = active.join("0");
    let original = fs::read(&slots).unwrap();
    assert_eq!(original.len(), 4 * 4096);
    fs::remove_file(&slots).unwrap();
    let damaged = image(root.path());
    assert!(
        host.open(root.path(), 2).is_err(),
        "missing slots opened empty"
    );
    assert_eq!(image(root.path()), damaged);
    fs::write(slots, original).unwrap();
    fs::remove_file(root.path().join("selector")).unwrap();
    let damaged = image(root.path());
    assert!(
        host.open(root.path(), 2).is_err(),
        "missing selector opened empty"
    );
    assert_eq!(image(root.path()), damaged);
    let legacy = Directory::default();
    assert!(
        legacy.open(root.path(), 2).is_err(),
        "format 1 created an empty partition over a missing selector"
    );
    assert!(legacy.destroy(root.path()).is_err());
    assert_eq!(image(root.path()), damaged);
}

#[test]
fn fixed_records_detect_torn_fields() {
    use exact_store_web::native::*;
    let selector = Selector {
        partition: 7,
        incarnation: 11,
        epoch: 3,
    };
    let bytes = selector_bytes(selector);
    assert_eq!(
        read_selector(&bytes),
        Ok(selector),
        "selector must carry its identity under checksum"
    );
    let slot = Slot {
        incarnation: 11,
        generation: 2,
        manifest: 7,
        logs: [0, 2],
        versions: [0, 1],
        ends: [0, 4132],
        commit: 1,
    };
    for head in [false, true] {
        let mut bytes = slot_bytes(slot, head);
        assert_eq!(
            bytes.len(),
            UNIT,
            "each slot occupies exactly one tear unit"
        );
        assert_eq!(read_slot(&bytes, head), Some(slot));
        for at in [0, 12, 20, 60, UNIT - 1] {
            bytes[at] ^= 1;
            assert_eq!(read_slot(&bytes, head), None);
            bytes[at] ^= 1;
        }
    }
}

#[cfg(feature = "observe")]
#[test]
fn barriers_count_only_the_changed_group() {
    use std::time::Instant;
    for retained in [8, 64] {
        let root = tempfile::tempdir().unwrap();
        let host = NativeDirectory::new(7, Default::default());
        let mut store = host
            .create(root.path(), 11, 1)
            .expect("open for barrier counts");
        store
            .commit(
                &Batch::new(
                    (0..retained).map(|i| Operation::Put(format!("base{i}").into(), vec![1])),
                )
                .unwrap(),
                Durability::Strict,
            )
            .unwrap();
        let mut prior = 0;
        for (count, mode, syncs) in [
            (1, Durability::Relaxed, 0),
            (1, Durability::Strict, 1),
            (100, Durability::Strict, 1),
        ] {
            let batch = Batch::new(
                (0..count).map(|i| Operation::Put(format!("row{i}").into(), vec![3; 128])),
            )
            .unwrap();
            store.take_io();
            let start = Instant::now();
            store.commit(&batch, mode).unwrap();
            let time = start.elapsed();
            let io = store.take_io();
            let entries = batch
                .entries()
                .map(|(k, v)| 6 + k.len() + v.map_or(0, |v| v.len()))
                .sum::<usize>();
            // The inner and outer frames each add an eight-byte word per unit crossed.
            let frame = (64 + entries + 16 * (1 + entries / 4000)) as u64;
            let bound = 4096 + frame + syncs * (frame + prior);
            let accepts = |io: exact_store_file_host::Io| {
                io.read_calls <= 2
                    && io.read_bytes <= 368
                    && io.write_calls == 2 + syncs
                    && io.write_bytes <= bound
                    && (io.sync_calls, io.renames, io.directory_syncs) == (syncs, 0, 0)
            };
            assert!(accepts(io), "reply exceeds one group and one head: {io:?}");
            prior = if syncs == 0 { prior + frame } else { 0 };
            if count == 100 {
                for _ in 0..2 {
                    store.commit(&batch, mode).unwrap();
                }
                assert!(
                    !accepts(store.take_io()),
                    "a repeated strict append escaped the work bound"
                );
            }
            println!(
                "{retained} retained {count} changed {mode:?} {io:?} {:?}",
                time
            );
        }
    }
}

fn reference(path: &Path) -> exact_store_reader::Outcome {
    let files = image(path);
    let selector = &files["selector"];
    let name = exact_store_reader::native_directory(7, selector).unwrap() + "/";
    let active = files
        .iter()
        .filter_map(|(p, b)| Some((p.strip_prefix(&name)?.to_string(), b.clone())))
        .collect();
    exact_store_reader::read_native(7, selector, &active)
}
fn agree(path: &Path, store: &impl Store, commit: u64) {
    let exact_store_reader::Outcome::Store(s) = reference(path) else {
        panic!("independent reader refused {commit}")
    };
    assert_eq!(s.last_commit, commit);
    let mut rows = Vec::new();
    store
        .range(
            exact_store_api::Range {
                lo: exact_store_api::Bound::Unbounded,
                hi: exact_store_api::Bound::Unbounded,
                reverse: false,
                limit: usize::MAX,
            },
            &mut |k, v| {
                rows.push((k.to_vec(), v.to_vec()));
                true
            },
        )
        .unwrap();
    assert_eq!(rows, s.rows);
}

#[test]
fn strict_after_relaxed_flushes_and_compacts() {
    let root = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(
        7,
        exact_store_web::Options {
            freeze_bytes: 1,
            slice_bytes: 4096,
            ..Default::default()
        },
    );
    let mut store = host.create(root.path(), 11, 1).unwrap();
    agree(root.path(), &store, 0);
    let mut most = 0;
    let mut compacted = false;
    for n in 1..=15 {
        store
            .commit(
                &row(&format!("key{n}"), 128),
                if n == 1 {
                    Durability::Relaxed
                } else {
                    Durability::Strict
                },
            )
            .unwrap();
        agree(root.path(), &store, n);
        if n == 1 {
            continue;
        }
        if n == 2 {
            drop(store);
            store = host.open(root.path(), 2).unwrap();
            agree(root.path(), &store, n);
        }
        for _ in 0..80 {
            let more = store.maintain().unwrap();
            agree(root.path(), &store, n);
            let exact_store_reader::Outcome::Store(r) = reference(root.path()) else {
                unreachable!()
            };
            compacted |= r.runs.len() < most;
            most = most.max(r.runs.len());
            if !more {
                break;
            }
        }
        if compacted {
            break;
        }
    }
    assert!(
        most >= 2 && compacted,
        "expected a flush and a compaction, reached {most} runs"
    );
}

#[test]
fn witnessed_damage_preserves_files_and_large_groups_seal() {
    for large in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let host = NativeDirectory::new(7, Default::default());
        let mut store = host.create(root.path(), 11, 1).unwrap();
        store
            .commit(
                &row("older", if large { 70000 } else { 30 }),
                Durability::Strict,
            )
            .unwrap();
        agree(root.path(), &store, 1);
        if large {
            store.maintain().unwrap();
        } else {
            store.commit(&row("newer", 30), Durability::Strict).unwrap();
        }
        drop(store);
        let path = host.active(root.path()).unwrap();
        let log = fs::read_dir(path)
            .unwrap()
            .map(Result::unwrap)
            .find(|e| e.file_name().to_string_lossy().starts_with('l'))
            .unwrap();
        let mut b = fs::read(log.path()).unwrap();
        let at = b.windows(5).position(|w| w == b"older").unwrap();
        b[at] ^= 1;
        fs::write(log.path(), b).unwrap();
        let original = image(root.path());
        assert!(
            matches!(
                reference(root.path()),
                exact_store_reader::Outcome::CannotRecover(_)
            ),
            "reader dropped a witnessed group"
        );
        assert!(
            matches!(host.open(root.path(), 2), Err(Refusal::CannotRecover(_))),
            "writer dropped a witnessed group"
        );
        assert_eq!(image(root.path()), original);
    }
}

#[test]
fn newest_root_requires_its_predecessors_files_at_fallback() {
    use exact_store_web::native::{read_slot, UNIT};
    let dir = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(7, Default::default());
    let mut h = host.create(dir.path(), 11, 1).unwrap();
    h.commit(&row("row", 8), Durability::Strict).unwrap();
    drop(h);
    drop(host.open(dir.path(), 2).unwrap());
    let p = host.active(dir.path()).unwrap().join("0");
    let mut b = fs::read(&p).unwrap();
    let (i, _) = b[..2 * UNIT]
        .chunks_exact(UNIT)
        .enumerate()
        .filter_map(|(i, b)| Some((i, read_slot(b, false)?.generation)))
        .max_by_key(|(_, g)| *g)
        .unwrap();
    b[i * UNIT + 40] ^= 1;
    fs::write(p, b).unwrap();
    let before = image(dir.path());
    assert!(matches!(
        reference(dir.path()),
        exact_store_reader::Outcome::CannotRecover(_)
    ));
    assert!(matches!(
        host.open(dir.path(), 2),
        Err(Refusal::CannotRecover(_))
    ));
    assert_eq!(image(dir.path()), before);
}

#[test]
fn selector_must_match_the_incarnation_and_account() {
    let dir = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(7, Default::default());
    drop(host.create(dir.path(), 11, 1).unwrap());
    let before = image(dir.path());
    assert!(NativeDirectory::new(8, Default::default())
        .open(dir.path(), 1)
        .is_err());
    assert_eq!(before, image(dir.path()));
    let active = host.active(dir.path()).unwrap();
    let other = tempfile::tempdir().unwrap();
    drop(host.create(other.path(), 12, 1).unwrap());
    let selector = fs::read(other.path().join("selector")).unwrap();
    fs::write(dir.path().join("selector"), &selector).unwrap();
    fs::rename(
        active,
        dir.path()
            .join(exact_store_reader::native_directory(7, &selector).unwrap()),
    )
    .unwrap();
    let before = image(dir.path());
    assert!(matches!(
        reference(dir.path()),
        exact_store_reader::Outcome::CannotRecover(_)
    ));
    assert!(matches!(
        host.open(dir.path(), 1),
        Err(Refusal::CannotRecover(_))
    ));
    assert_eq!(before, image(dir.path()));
}

#[test]
fn unsealed_large_group_has_the_trailing_floor() {
    let dir = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(7, Default::default());
    let mut h = host.create(dir.path(), 11, 1).unwrap();
    let mut v = vec![0; 80_000];
    v[30_000] = 1;
    h.commit(
        &Batch::new([Operation::Put(b"large".to_vec(), v)]).unwrap(),
        Durability::Strict,
    )
    .unwrap();
    agree(dir.path(), &h, 1);
    // Simulate power loss before the worker runs its post-reply seal.
    drop(h);
    let active = host.active(dir.path()).unwrap();
    let log = fs::read_dir(active)
        .unwrap()
        .map(Result::unwrap)
        .find(|e| e.file_name().to_string_lossy().starts_with('l'))
        .unwrap()
        .path();
    let bytes = fs::read(&log).unwrap();
    let sector = bytes
        .chunks_exact(512)
        .enumerate()
        .skip(40)
        .find(|(_, s)| s.iter().filter(|&&v| v != 0).count() == 1 && s.contains(&1))
        .unwrap()
        .0
        * 512;
    let mut post = bytes.clone();
    let pos = post[sector..sector + 512]
        .iter()
        .position(|&x| x == 1)
        .unwrap();
    post[sector + pos] ^= 1;
    let mut pre = bytes;
    pre[sector..sector + 512].fill(0);
    assert_eq!(
        pre, post,
        "one lost sector before the barrier equals one flipped bit before the seal"
    );
    fs::write(log, &pre).unwrap();
    let h = host.open(dir.path(), 1).unwrap();
    agree(dir.path(), &h, 0);
}

#[test]
fn complete_head_names_the_end_and_recovery_ignores_torn_heads() {
    use exact_store_web::native::UNIT;
    let dir = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(7, Default::default());
    let mut h = host.create(dir.path(), 11, 1).unwrap();
    let selector = fs::read(dir.path().join("selector")).unwrap();
    let p = host.active(dir.path()).unwrap().join("0");
    for (i, mode) in [Durability::Relaxed, Durability::Strict]
        .into_iter()
        .enumerate()
    {
        h.commit(&row(&format!("{i}"), 10), mode).unwrap();
        let b = fs::read(&p).unwrap();
        let head = exact_store_reader::native_head(&selector, &b).unwrap();
        assert_eq!(head.commit, i as u64 + 1);
        let log = p.with_file_name(format!("l{}-{}", head.logs[1], head.versions[1]));
        assert_eq!(head.ends[1], fs::metadata(log).unwrap().len());
        assert!(p.with_file_name(format!("m{}", head.manifest)).exists());
    }
    drop(h);
    let mut b = fs::read(&p).unwrap();
    b[2 * UNIT..].fill(0);
    fs::write(p, b).unwrap();
    let reopened = host.open(dir.path(), 2).unwrap();
    agree(dir.path(), &reopened, 2);
}

fn copied_fixture() -> BTreeMap<String, Vec<u8>> {
    include_str!("../fixtures/format-2/strict.txt")
        .split("\n@")
        .map(|part| {
            let (name, bytes) = part.trim_start_matches('@').split_once('\n').unwrap();
            (name.to_string(), super::fixture::decode(bytes))
        })
        .collect()
}

#[test]
fn both_decoders_read_the_frozen_format_two_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(7, Default::default());
    let mut h = host.create(dir.path(), 11, 1).unwrap();
    h.commit(&row("relaxed", 20), Durability::Relaxed).unwrap();
    h.commit(&row("strict", 20), Durability::Strict).unwrap();
    drop(h);
    let actual = image(dir.path());
    let expected = copied_fixture();
    assert_eq!(actual, expected, "the provisional format 2 image changed");
    let dir = tempfile::tempdir().unwrap();
    for (name, b) in expected {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b).unwrap();
    }
    assert!(
        matches!(reference(dir.path()),exact_store_reader::Outcome::Store(s) if s.last_commit==2 && s.rows.len()==2)
    );
    let h = host.open(dir.path(), 2).unwrap();
    agree(dir.path(), &h, 2);
}

#[test]
fn surviving_records_can_come_from_different_copies() {
    let dir = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(7, Default::default());
    let mut h = host.create(dir.path(), 11, 1).unwrap();
    for (name, mode) in [
        ("first", Durability::Relaxed),
        ("middle", Durability::Relaxed),
        ("last", Durability::Strict),
    ] {
        h.commit(&row(name, 10), mode).unwrap();
    }
    drop(h);
    let active = host.active(dir.path()).unwrap();
    let log = fs::read_dir(active)
        .unwrap()
        .map(Result::unwrap)
        .find(|e| e.file_name().to_string_lossy().starts_with('l'))
        .unwrap()
        .path();
    let mut b = fs::read(&log).unwrap();
    let middle = b.windows(6).position(|k| k == b"middle").unwrap();
    let last = b.windows(4).rposition(|k| k == b"last").unwrap();
    b[middle] ^= 1;
    b[last] ^= 1;
    fs::write(log, b).unwrap();
    assert!(
        matches!(reference(dir.path()),exact_store_reader::Outcome::Store(s) if s.last_commit==3),
        "reader discarded a record whole in the other copy"
    );
    let h = host.open(dir.path(), 2).unwrap();
    agree(dir.path(), &h, 3);
}

#[test]
fn rejected_tail_is_replaced_without_truncating_its_open_inode() {
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Write};
    let dir = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(7, Default::default());
    let mut h = host.create(dir.path(), 11, 1).unwrap();
    h.commit(&row("covered", 300), Durability::Strict).unwrap();
    let active = host.active(dir.path()).unwrap();
    let logical_disk = image(dir.path())
        .values()
        .map(|b| b.len() as u64)
        .sum::<u64>();
    assert_eq!(h.space().unwrap().disk, logical_disk);
    drop(h);
    let log = fs::read_dir(active)
        .unwrap()
        .map(Result::unwrap)
        .find(|e| e.file_name().to_string_lossy().starts_with('l'))
        .unwrap()
        .path();
    OpenOptions::new()
        .append(true)
        .open(&log)
        .unwrap()
        .write_all(b"unacknowledged tail")
        .unwrap();
    let original = fs::read(&log).unwrap();
    let mut pin = File::open(&log).unwrap();
    let h = host.open(dir.path(), 2).unwrap();
    agree(dir.path(), &h, 1);
    assert!(!log.exists());
    let mut held = Vec::new();
    pin.read_to_end(&mut held).unwrap();
    assert_eq!(
        held, original,
        "recovery truncated an already published file"
    );
}
