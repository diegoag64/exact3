//! Boundaries at a stopped session's first write (LLP 1172.026.004.002.001 §3).
use super::*;
use crate::native::cuts_tests::{digest, selected};
use exact_store_reader::{read_native, read_native_synced, Outcome};
use std::collections::BTreeSet;

fn reader_epochs(image: &Image, rows: &Rows) -> (Epoch, Epoch) {
    let (selector, files) = selected(image).unwrap();
    let check = |out| {
        let Outcome::Store(view) = out else {
            panic!("reader refused the submitted prefix: {out:?}");
        };
        assert_eq!(&view.rows, rows);
        view.epoch
    };
    (
        check(read_native(7, &selector, &files)),
        check(read_native_synced(7, &selector, &files)),
    )
}

fn large_limits() -> Options {
    Options {
        freeze_bytes: 64 << 20,
        freeze_entries: 1 << 20,
        freeze_extent: 64 << 20,
        backpressure_bytes: 64 << 20,
        replay_bytes: 64 << 20,
        replay_entries: 1 << 20,
        ..Default::default()
    }
}

/// Defer the freeze until a successor with ordinary limits runs maintenance.
fn stopped_large_log(path: &Path) -> Rows {
    let first = NativeDirectory::new(7, large_limits());
    let mut store = first.create(path, 11, 1).unwrap();
    let rows: Rows = (1..=150).map(|key| row(key, 30_000)).collect();
    for key in 1..=150 {
        store.commit(&put(key, 30_000), Durability::Strict).unwrap();
    }
    rows
}

fn replace_first(host: &NativeDirectory, path: &Path) -> (Handle, u64, Vec<NativeOp>) {
    let old = live(path, host);
    let ino = fs::metadata(&old).unwrap().ino();
    take(host);
    let (mut store, epoch) = host.open_next(path).unwrap();
    assert_eq!(epoch, 2);
    let open = count(&take(host));
    assert_eq!((open.writes, open.barriers, open.made), (3, 2, 0));
    for _ in 0..200 {
        store.maintain().unwrap();
        if live(path, host) != old {
            break;
        }
    }
    assert_ne!(live(path, host), old);
    (store, ino, take(host))
}

#[test]
fn replacing_the_first_log_after_a_deferred_start_covers_its_floor() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    let rows = stopped_large_log(path);
    let host = NativeDirectory::new(7, Default::default());
    let (store, ino, ops) = replace_first(&host, path);
    let first_old_write = ops
        .iter()
        .position(|op| matches!(op, NativeOp::Write(i,..) if *i == ino))
        .unwrap();
    assert!(matches!(&ops[first_old_write], NativeOp::Write(_, _, b) if
        b.starts_with(b"ExFloor2") && b.get(UNIT..UNIT+8) == Some(b"ExFloor2")));
    assert!(ops[first_old_write + 1..]
        .iter()
        .any(|op| matches!(op, NativeOp::Sync(i) if *i == ino)));
    drop(store);
    assert_eq!(reader_epochs(&Tree::take(path).image(), &rows), (2, 2));
    let (store, epoch) = host.open_next(path).unwrap();
    assert_eq!(epoch, 3);
    assert_eq!(all_rows(&store).unwrap(), rows);
}

#[test]
fn cuts_inside_an_equal_identity_seal_keep_the_advertised_end() {
    for epoch in [1, 2] {
        let host = NativeDirectory::new(7, Default::default());
        let (root, store) = two_strict(&host);
        drop(store);
        let path = root.path();
        let log = live(path, &host);
        let name = log.file_name().unwrap().to_str().unwrap();
        let base = Base::take(path.to_owned());
        take(&host);
        let (store, _) = repeated_session(&host, path, epoch).unwrap();
        drop(store);
        let ops = take(&host);
        let (floor, pair) = ops
            .iter()
            .find_map(|op| match op {
                NativeOp::Write(_, at, b) if b.starts_with(b"ExFloor2") => {
                    Some((*at, b.as_slice()))
                }
                _ => None,
            })
            .unwrap();
        let end = (floor + 2 * UNIT) as u64;
        let mut model = base.model();
        let rows = vec![row(1, 50), row(2, 50)];
        let mut seen = BTreeSet::new();
        let mut states = BTreeSet::new();
        for next in ops.iter().map(Some).chain([None]) {
            model.images(path, |image| {
                if !seen.insert(digest(&image)) {
                    return;
                }
                let (full, synced) = reader_epochs(&image, &rows);
                assert!((1..=epoch).contains(&full) && (1..=full).contains(&synced));
                let (selector, files) = selected(&image).unwrap();
                let advertised = exact_store_reader::native_head(&selector, &files["0"])
                    .unwrap()
                    .ends[1]
                    == end;
                let intact = files[name].get(floor..floor + pair.len()) == Some(pair);
                // Even an unreturned head through the pair followed its successful log sync.
                assert!(!advertised || intact);
                states.insert((intact, advertised));
                let cut = materialize(&image);
                let reader = NativeDirectory::new(7, Default::default());
                let (store, granted) = reader.open_next(cut.path()).unwrap();
                assert!(granted > full);
                assert_eq!(all_rows(&store).unwrap(), rows);
            });
            if let Some(op) = next {
                model.step(op);
            }
        }
        assert_eq!(states, [(false, false), (true, false), (true, true)].into());
    }
}

#[test]
fn a_failed_sync_keeps_cached_bytes_separate_from_the_medium() {
    let host = NativeDirectory::new(7, Default::default());
    let (root, mut store) = two_strict(&host);
    let path = root.path();
    let ino = fs::metadata(live(path, &host)).unwrap().ino();
    let base = Base::take(path.to_owned());
    let mut medium = base.model();
    take(&host);
    *host.fault.borrow_mut() = Some(Box::new(move |op| {
        matches!(op, NativeOp::Sync(i) if *i == ino).then_some(io::ErrorKind::Other)
    }));
    assert!(matches!(
        store.commit(&put(3, 50), Durability::Strict),
        Err(Refusal::HostFailure(_))
    ));
    drop(store);
    let mut failed = false;
    for op in take(&host) {
        if matches!(op, NativeOp::Sync(i) if i == ino) {
            failed = true;
            medium.lose(ino);
        } else {
            medium.step(&op);
        }
    }
    assert!(failed);
    let prior = vec![row(1, 50), row(2, 50)];
    let cached = vec![row(1, 50), row(2, 50), row(3, 50)];
    // A cut discards the cache. Neither this successor nor its successor gets the lost write.
    medium.images(path, |image| {
        assert_eq!(reader_epochs(&image, &prior), (1, 1));
        let cut = materialize(&image);
        let fresh = NativeDirectory::new(7, Default::default());
        for epoch in [2, 3] {
            let (h, grant) = fresh.open_next(cut.path()).unwrap();
            assert_eq!(grant, epoch);
            assert_eq!(all_rows(&h).unwrap(), prior);
        }
    });
    // Before a cut, the cache still supplies the complete suffix. Recovery must protect it
    // in a new file before the rows it returns can survive the next power cut.
    let (h, grant) = host.open_next(path).unwrap();
    assert_eq!(grant, 2);
    assert_eq!(all_rows(&h).unwrap(), cached);
    let ops = take(&host);
    assert_eq!(count(&ops).made, 1);
    for op in &ops {
        medium.step(op);
    }
    medium.images(path, |image| {
        assert_eq!(reader_epochs(&image, &cached), (2, 2));
    });
}

#[test]
fn the_first_append_reinstates_a_lost_freeze_frame_at_the_named_end() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    let rows = stopped_large_log(path);
    let host = NativeDirectory::new(7, Default::default());
    let (store, _, _) = replace_first(&host, path);
    let Disk::Two(v) = &store.disk else {
        unreachable!()
    };
    let end = {
        let v = v.borrow();
        assert_ne!(v.root.logs[0], 0);
        assert_eq!(v.root.logs, v.engine_logs());
        let end = v.log(v.live_file()).unwrap().synced;
        assert_eq!(end, v.root.frames[1]);
        end as usize
    };
    drop(store);
    let file = live(path, &host);
    let mut bytes = fs::read(&file).unwrap();
    assert_eq!(&bytes[end..end + 8], b"ExGroup2");
    bytes[end..].fill(0);
    fs::write(file, bytes).unwrap();
    let image = Tree::take(path).image();
    for raised in [false, true] {
        let host = NativeDirectory::new(7, large_limits());
        let cut = materialize(&image);
        let path = cut.path();
        let mut h = if raised {
            host.open_next(path).unwrap().0
        } else {
            host.open(path, 2).unwrap()
        };
        assert_eq!(count(&take(&host)).made, 0);
        assert_eq!(all_rows(&h).unwrap(), rows);
        h.commit(&put(151, 50), Durability::Strict).unwrap();
        drop(h);
        let mut rows = rows.clone();
        rows.push(row(151, 50));
        let epoch = 2 + u64::from(raised);
        assert_eq!(
            reader_epochs(&Tree::take(path).image(), &rows),
            (epoch, epoch)
        );
        let (h, grant) = host.open_next(path).unwrap();
        assert_eq!(grant, epoch + 1);
        assert_eq!(all_rows(&h).unwrap(), rows);
    }
}

/// Until the new file is synced, every reachable slot still names the previous files.
/// Collapse only that unreferenced file's pending extent and sector contents. Apply all
/// of its writes at the real barrier, then walk every remaining cut in the ordinary model.
fn recovery_cuts(base: &Base, ops: &[NativeOp], initial: &Image, rows: &Rows) -> usize {
    let (fresh, name) = ops
        .iter()
        .find_map(|op| match op {
            NativeOp::Create(id, p) => {
                Some((*id, p.strip_prefix(&base.root).unwrap().to_str().unwrap()))
            }
            _ => None,
        })
        .unwrap();
    let mut model = base.model();
    let mut pending = Vec::new();
    let mut synced = false;
    let mut seen = BTreeSet::new();
    let mut count = 0;
    for next in ops.iter().map(Some).chain([None]) {
        model.images(&base.root, |image| {
            if !seen.insert((synced, digest(&image))) {
                return;
            }
            if !synced {
                // Equality of every earlier file, including the complete slots file, makes the
                // choice of contents for this one new name immaterial to either reader.
                assert!(initial.iter().all(|(p, b)| image.get(p) == Some(b)));
                assert!(image.keys().all(|p| initial.contains_key(p) || p == name));
            }
            reader_epochs(&image, rows);
            let dir = materialize(&image);
            let host = NativeDirectory::new(7, Default::default());
            let (h, _) = host.open_next(dir.path()).unwrap();
            assert_eq!(all_rows(&h).unwrap(), *rows);
            count += 1;
        });
        match next {
            Some(op @ (NativeOp::Write(id, ..) | NativeOp::Truncate(id, ..)))
                if *id == fresh && !synced =>
            {
                pending.push(op)
            }
            Some(op @ NativeOp::Sync(id)) if *id == fresh && !synced => {
                assert!(pending
                    .iter()
                    .any(|op| matches!(op, NativeOp::Write(_, 0, b) if b.len() > 10 * UNIT)));
                for write in pending.drain(..) {
                    model.step(write);
                }
                model.step(op);
                synced = true;
            }
            Some(op) => model.step(op),
            None => (),
        }
    }
    assert!(synced);
    assert_eq!(model.sampled(), 0);
    count
}

#[test]
fn cuts_of_a_torn_relaxed_tail_exhaust_the_reachable_recovery_files() {
    let host = NativeDirectory::new(7, Default::default());
    let (root, mut h) = two_strict(&host);
    let path = root.path();
    let mut crash = Base::take(path.to_owned()).model();
    take(&host);
    h.commit(&put(3, 50), Durability::Relaxed).unwrap();
    drop(h);
    for op in take(&host) {
        crash.step(&op);
    }
    let rows = vec![row(1, 50), row(2, 50)];
    let mut torn = BTreeSet::new();
    let mut images = 0;
    let mut recovered = 0;
    crash.images(path, |image| {
        let (selector, files) = selected(&image).unwrap();
        let Outcome::Store(view) = read_native(7, &selector, &files) else {
            panic!("relaxed cut lost the store")
        };
        if view.rows != rows {
            assert_eq!(view.rows, [row(1, 50), row(2, 50), row(3, 50)]);
            return;
        }
        if !torn.insert(digest(&image)) {
            return;
        }
        let dir = materialize(&image);
        let host = NativeDirectory::new(7, Default::default());
        let base = Base::take(dir.path().to_owned());
        let (h, epoch) = host.open_next(dir.path()).unwrap();
        assert_eq!(epoch, 2);
        assert_eq!(all_rows(&h).unwrap(), rows);
        drop(h);
        let ops = take(&host);
        if count(&ops).made == 0 {
            return;
        }
        recovered += 1;
        images += recovery_cuts(&base, &ops, &image, &rows);
    });
    assert_eq!(crash.sampled(), 0);
    assert!(recovered >= 2 && images > 0);
    assert_eq!(torn.len(), recovered + 1);
    println!(
        "{} starting images without row 3, {images} reachable recovery images",
        torn.len()
    );
}
