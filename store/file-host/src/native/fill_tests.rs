//! A fill writes only zeros past every appended byte (LLP 1172.026.004.002.003 §4): every
//! image the cut model gives before, in and after a fill's write and its barrier, between
//! a fill and the commits that use its room, and across a replacement with its staged fill,
//! reads the acknowledged prefix in the independent reader and in a writer's open. On a
//! full volume a fill that cannot allocate is skipped and owed no retry.
use super::cuts_tests::Base;
use super::explore_tests::{
    all_rows, digest, materialize, opened_commit, reader, writer, Rows, Tree, PARTITION,
};
use super::fill::{Seed, AHEAD, FILL, LEAST};
use super::*;
use exact_store_api::Operation;
use exact_store_faults::{NativeCut, NativeOp};
use std::collections::BTreeSet;

fn volume(h: &Handle) -> std::cell::RefMut<'_, Volume> {
    let Disk::Two(v) = &h.disk else {
        unreachable!()
    };
    v.borrow_mut()
}
fn events(h: &Handle) -> Vec<NativeOp> {
    volume(h).names.events.take()
}
fn key(n: u32) -> Vec<u8> {
    n.to_be_bytes().to_vec()
}
fn value(n: u32, size: usize) -> Vec<u8> {
    vec![(n % 251) as u8; size]
}
fn put(h: &mut Handle, n: u32, size: usize, mode: Durability) {
    let batch = Batch::new([Operation::Put(key(n), value(n, size))]).unwrap();
    h.commit(&batch, mode).unwrap();
}
fn rows(n: u32, size: usize) -> Rows {
    (1..=n).map(|i| (key(i), value(i, size))).collect()
}
/// The live log's appended end and the end of its written room.
fn room(h: &Handle) -> (u64, u64) {
    let v = volume(h);
    let log = v.log(v.live_file()).unwrap();
    (log.physical, v.filled())
}

/// Judges every image before each operation of `ops` and after the last.
fn cut_images(
    model: &mut NativeCut,
    root: &Path,
    ops: &[NativeOp],
    mut check: impl FnMut(BTreeMap<String, Vec<u8>>) -> Result<(), String>,
) -> Result<usize, String> {
    let mut images = 0;
    let mut judge = |model: &NativeCut| {
        let mut error = None;
        model.images(root, |image| {
            if error.is_none() {
                images += 1;
                error = check(image).err();
            }
        });
        error.map_or(Ok(()), Err)
    };
    for (i, op) in ops.iter().enumerate() {
        judge(model).map_err(|e| format!("cut before operation {i} of {}: {e}", ops.len()))?;
        model.step(op);
    }
    judge(model).map_err(|e| format!("cut after the last of {} operations: {e}", ops.len()))?;
    Ok(images)
}

/// The reader keeps at least `lo` commits, and a fresh writer reads the same prefix.
fn cuts(base: &Base, ops: &[NativeOp], lo: u32, size: usize) -> Result<usize, String> {
    let mut seen = BTreeSet::new();
    cut_images(&mut base.model(), &base.root, ops, |image| {
        let (read, n) = reader(&image)?;
        let n = u32::try_from(n).unwrap();
        if n < lo || read != rows(n, size) {
            return Err(format!("the reader read {} rows at commit {n}", read.len()));
        }
        if seen.insert(digest(&image)) {
            let (opened, _) = writer(&image, 2);
            if opened.as_ref() != Ok(&read) {
                return Err(format!("the writer opened {opened:?} beside the reader"));
            }
        }
        Ok(())
    })
}

fn fill_ops(ops: &[NativeOp]) -> usize {
    ops.iter()
        .filter(|op| matches!(op, NativeOp::Write(_, _, b) if b.len() >= 4096 && b.iter().all(|&x| x == 0)))
        .count()
}

/// A fill after a strict commit, then relaxed and strict commits in its room.
fn fill_then_commits(seed: Seed) -> Result<(usize, usize), String> {
    let root = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(PARTITION, Default::default());
    let mut h = host.create(root.path(), 11, 1).unwrap();
    volume(&h).fill_seed(seed);
    put(&mut h, 1, 50, Durability::Strict);
    let base = Base::take(root.path().to_owned());
    events(&h);
    while h.maintain().unwrap() {}
    let filled = events(&h);
    assert!(fill_ops(&filled) >= 1, "the worker wrote no fill");
    let (end, written) = room(&h);
    assert!(
        written >= end + LEAST,
        "room {written} short of {end} + LEAST"
    );
    let first = cuts(&base, &filled, 1, 50)?;
    let second = Base::take(root.path().to_owned());
    put(&mut h, 2, 50, Durability::Relaxed);
    put(&mut h, 3, 50, Durability::Strict);
    let (after, _) = room(&h);
    assert!(after <= written, "the commits passed the written room");
    let used = cuts(&second, &events(&h), 1, 50)?;
    Ok((first, used))
}

#[test]
fn every_cut_of_a_fill_and_of_the_commits_in_its_room_keeps_the_acknowledged_prefix() {
    if AHEAD == 0 {
        return;
    }
    let (fill, used) = fill_then_commits(Seed::None).unwrap();
    println!("{fill} images across a fill, {used} across the commits in its room");
}

#[test]
fn a_fill_over_appended_bytes_is_refused_by_the_cut_model() {
    if AHEAD == 0 {
        return;
    }
    let refused = fill_then_commits(Seed::OverAppended).unwrap_err();
    assert!(
        refused.contains("CannotRecover") || refused.contains("rows at commit"),
        "{refused}"
    );
    println!("OverAppended refused: {refused}");
}

#[test]
fn stale_sectors_under_a_fill_keep_the_acknowledged_prefix_through_a_second_cut() {
    if AHEAD == 0 {
        return;
    }
    let (root, host, mut h) = fixture();
    host.medium.borrow_mut().counted = false;
    put(&mut h, 1, 50, Durability::Strict);
    let base = Base::take(root.path().to_owned());
    events(&h);
    drain(&mut h).unwrap();
    let ops = events(&h);
    let (first, (inode, at)) = ops
        .iter()
        .enumerate()
        .find_map(|(i, op)| match op {
            NativeOp::Write(inode, at, bytes) if bytes.len() >= (LEAST / 2) as usize => {
                assert!(bytes.iter().all(|&b| b == 0));
                Some((i, (*inode, *at)))
            }
            _ => None,
        })
        .expect("the first fill must write at least half the room");
    let (path, _, bytes) = base.files.iter().find(|(_, id, _)| *id == inode).unwrap();
    let log = path.strip_prefix(&base.root).unwrap().to_str().unwrap();
    let mut stale = bytes.clone();
    assert_eq!(at % UNIT, 0);
    assert!(stale[at..at + UNIT].iter().all(|&b| b == 0));
    stale[at..at + 512].fill(0xa5);
    stale[at + UNIT - 512..at + UNIT].fill(0x5a);

    let mut model = base.model();
    for op in &ops[..first] {
        model.step(op);
    }
    // The allocation becomes visible at the first zero write, before its data lands.
    // The two old sectors are within the stable length and can tear independently.
    model.existing(path.clone(), inode, stale);
    let expected = (rows(1, 50), 1);
    let (mut seen, mut masks) = (BTreeSet::new(), BTreeSet::new());
    let (mut stale_images, mut recovered, mut second) = (0, 0, 0);
    let images = cut_images(&mut model, &base.root, &ops[first..], |image| {
        let id = digest(&image);
        let left = image[log][at] == 0xa5;
        let right = image[log][at + UNIT - 512] == 0x5a;
        masks.insert((left, right));
        stale_images += usize::from(left || right);
        if reader(&image)? != expected {
            return Err(format!(
                "first image {id:016x} changed the acknowledged prefix"
            ));
        }
        if !seen.insert(id) {
            return Ok(());
        }
        let root = materialize(&image);
        let base = Tree::take(root.path());
        let host = NativeDirectory::new(PARTITION, Default::default());
        host.medium.borrow_mut().counted = false;
        let h = host
            .open(root.path(), 2)
            .map_err(|e| format!("open of {id:016x}: {e:?}"))?;
        let read = all_rows(&h).map_err(|e| format!("scan of {id:016x}: {e:?}"))?;
        if (read, opened_commit(&h)) != expected {
            return Err(format!("open of {id:016x} changed the acknowledged prefix"));
        }
        let ops = host.events.take();
        let ops: Vec<_> = ops.into_iter().filter(NativeOp::changes).collect();
        recovered += usize::from((left || right) && !ops.is_empty());
        second += cut_images(&mut base.model(), &base.root, &ops, |image| {
            if reader(&image)? != expected {
                return Err(format!(
                    "second image {:016x} changed the acknowledged prefix",
                    digest(&image)
                ));
            }
            Ok(())
        })
        .map_err(|e| format!("after first image {id:016x}: {e}"))?;
        Ok(())
    })
    .unwrap();
    assert_eq!(masks.len(), 4, "both sectors must tear independently");
    assert!(stale_images >= 4 && recovered >= 3 && second > images);
    println!("{images} first-cut images, {stale_images} with stale bytes, {recovered} stale images recovered, {second} second-cut images");
}

/// At idle, a dead prefix past 2 MiB replaces the live log, the fresh log beginning with
/// its staged fill, and the worker fills its room before it rests; every cut of that work
/// and of the commit after it keeps the acknowledged prefix.
#[test]
fn every_cut_of_a_replacement_with_its_staged_fill_keeps_the_acknowledged_prefix() {
    if AHEAD == 0 {
        return;
    }
    const SIZE: usize = 16 << 10;
    let root = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(PARTITION, Default::default());
    let mut h = host.create(root.path(), 11, 1).unwrap();
    let mut n = 0;
    let (images, fills) = loop {
        n += 1;
        assert!(n < 1_000, "no idle replacement");
        put(&mut h, n, SIZE, Durability::Strict);
        while !volume(&h).owes_idle_replacement() && h.maintain().unwrap() {}
        if !volume(&h).owes_idle_replacement() {
            continue;
        }
        let first = volume(&h).live_file();
        let base = Base::take(root.path().to_owned());
        events(&h);
        while h.maintain().unwrap() {}
        let replaced = events(&h);
        assert_ne!(volume(&h).live_file(), first, "idle replaced the log");
        let (end, written) = room(&h);
        assert!(written > end + FILL, "room {written} short of {end} + FILL");
        break (
            cuts(&base, &replaced, n, SIZE).unwrap(),
            fill_ops(&replaced),
        );
    };
    let (_, written) = room(&h);
    let second = Base::take(root.path().to_owned());
    put(&mut h, n + 1, SIZE, Durability::Strict);
    assert!(room(&h).0 <= written, "the commit passed the written room");
    let used = cuts(&second, &events(&h), n, SIZE).unwrap();
    println!("{images} images across an idle replacement and {fills} fills, {used} across the commit after it");
}

fn drain(h: &mut Handle) -> Result<(), Refusal> {
    for _ in 0..100 {
        if !h.maintain()? {
            return Ok(());
        }
    }
    panic!("the worker did not come to rest")
}

fn fixture() -> (tempfile::TempDir, NativeDirectory, Handle) {
    let root = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(PARTITION, Default::default());
    let h = host.create(root.path(), 11, 1).unwrap();
    (root, host, h)
}

#[test]
fn clean_reopens_keep_the_written_room_for_small_commits() {
    use super::volume::Contents;

    if AHEAD == 0 {
        return;
    }
    // Each session's fill bytes, and how far the log's appended end moved after the first.
    let run = |sessions, forget_room| {
        let (root, host, mut h) = fixture();
        host.medium.borrow_mut().counted = false;
        let (mut counts, mut ends) = (Vec::new(), Vec::new());
        for n in 1..=sessions {
            put(&mut h, n, 50, Durability::Strict);
            drain(&mut h).unwrap();
            counts.push(h.take_io().fill_log_bytes);
            ends.push(room(&h).0);
            host.close(h).unwrap();
            h = host.open(root.path(), 1).unwrap();
            if forget_room {
                let mut v = volume(&h);
                let live = v.live_file();
                let Contents::Log(log) = &mut v.files.get_mut(&live).unwrap().contents else {
                    unreachable!();
                };
                log.fill_end = 0;
            }
        }
        assert_eq!(all_rows(&h).unwrap(), rows(sessions, 50));
        (counts, ends[sessions as usize - 1] - ends[0])
    };
    // The first session writes the small store's room; later sessions write zeros only
    // for room the commits used, never again over room already written.
    let check = |(counts, used): (Vec<u64>, u64)| {
        let repeated = counts[1..].iter().sum::<u64>();
        if counts[0] != LEAST || repeated > used.next_multiple_of(UNIT as u64) {
            return Err(format!(
                "small clean sessions rewrote {repeated} B for {used} B used: {counts:?}"
            ));
        }
        Ok(())
    };
    for sessions in [1, 10] {
        let start = std::time::Instant::now();
        let (counts, used) = run(sessions, false);
        println!(
            "{sessions} one-commit sessions, fill bytes per session: {counts:?}, {used} B used, {:?}",
            start.elapsed()
        );
        check((counts, used)).unwrap();
    }
    let refused = check(run(10, true)).unwrap_err();
    assert!(refused.contains("rewrote"), "{refused}");
    println!("forgetting the extent refused: {refused}");
}

#[test]
fn a_read_only_session_leaves_the_log_at_its_original_length() {
    for has_row in [false, true] {
        let (root, host, mut h) = fixture();
        if has_row {
            put(&mut h, 1, 50, Durability::Strict);
        }
        host.close(h).unwrap();
        let mut h = host.open(root.path(), 1).unwrap();
        assert_eq!(h.get(&key(1)).unwrap(), has_row.then(|| value(1, 50)));
        let length = h.witnesses().extent;
        events(&h);
        drain(&mut h).unwrap();
        let ops = events(&h);
        assert_eq!(fill_ops(&ops), 0, "a read-only session wrote fills");
        let rest = super::clean_tests::count(&ops);
        assert_eq!((rest.writes, rest.barriers), (0, 0));
        assert_eq!(h.witnesses().extent, length);
        assert_eq!(length, super::log::STEP);
        host.close(h).unwrap();
        super::names::take_work();
        let _h = host.open(root.path(), 1).unwrap();
        let read = super::names::take_work().by[4].read_bytes;
        assert_eq!(read, super::log::STEP);
        println!("read-only rest length {length} B, log read {read} B");
    }
}

#[test]
fn a_strict_commit_fills_only_on_linux_and_android() {
    let (_root, _host, mut h) = fixture();
    put(&mut h, 1, 50, Durability::Strict);
    events(&h);
    drain(&mut h).unwrap();
    let fills = fill_ops(&events(&h));
    assert_eq!(
        fills > 0,
        cfg!(any(target_os = "linux", target_os = "android"))
    );
}

#[test]
fn fills_leave_space_for_an_unclean_open() {
    if AHEAD == 0 {
        return;
    }
    let (root, host, mut h) = fixture();
    put(&mut h, 1, 50, Durability::Strict);
    let free = super::log::STEP + 128 * 1024;
    host.medium.borrow_mut().free = Some(free);
    drain(&mut h).expect("a fill must leave the recovery allocation alone");
    assert!(
        host.medium.borrow().free.unwrap() >= super::log::STEP,
        "fills spent space required to recover the live log"
    );
    drop(h);
    let h = host.open(root.path(), 2).expect("unclean open must fit");
    assert_eq!(h.get(&key(1)).unwrap(), Some(value(1, 50)));
}

#[test]
fn a_fill_inside_the_length_checks_the_zero_write() {
    if AHEAD == 0 {
        return;
    }
    let (_root, host, mut h) = fixture();
    put(&mut h, 1, 50, Durability::Strict);
    set_end(&h, super::log::STEP, 2 * super::log::STEP);
    host.medium.borrow_mut().free = Some(FILL / 2);
    events(&h);
    drain(&mut h).unwrap();
    assert_eq!(
        fill_ops(&events(&h)),
        0,
        "a 512 KiB fill ran with only 256 KiB free"
    );
}

#[test]
fn an_optional_fill_does_not_refuse_the_next_bulk_offer() {
    if AHEAD == 0 {
        return;
    }
    let (_root, host, mut h) = fixture();
    put(&mut h, 1, 50, Durability::Strict);
    h.maintain().unwrap();
    host.medium.borrow_mut().free = Some(768 << 10);
    while h.commit_held(0, 0) {
        h.maintain()
            .expect("the pre-offer loop rejected an 80 KiB request that fits");
    }
    put(&mut h, 2, 80 << 10, Durability::Strict);
    assert_eq!(h.get(&key(2)).unwrap(), Some(value(2, 80 << 10)));
}

#[test]
fn a_transient_fill_failure_neither_reaches_the_caller_nor_latches() {
    if AHEAD == 0 {
        return;
    }
    let (_root, _host, mut h) = fixture();
    put(&mut h, 1, 50, Durability::Strict);
    assert_eq!(h.maintain(), Ok(true));
    volume(&h).set_fill_due();
    volume(&h).names.inject(|op| match op {
        NativeOp::Write(_, _, bytes) if bytes.iter().all(|&b| b == 0) => Some(io::ErrorKind::Other),
        _ => None,
    });
    assert!(
        h.maintain().is_ok(),
        "the transient fill error escaped maintenance"
    );
    drain(&mut h).unwrap();
    assert!(
        room(&h).1 >= room(&h).0 + LEAST / 2,
        "a transient error disabled the fill"
    );
}

#[test]
fn fills_leave_the_relaxed_append_to_the_normal_barrier() {
    if AHEAD == 0 {
        return;
    }
    let (_root, _host, mut h) = fixture();
    put(&mut h, 1, 50, Durability::Strict);
    assert_eq!(h.maintain(), Ok(true));
    put(&mut h, 2, 50, Durability::Relaxed);
    events(&h);
    drain(&mut h).unwrap();
    assert_eq!(
        fill_ops(&events(&h)),
        0,
        "a fill synced a pending relaxed append"
    );
    h.take_io();
    put(&mut h, 3, 50, Durability::Strict);
    assert_eq!(
        h.take_io().sync_calls,
        1,
        "the strict commit must cover both records"
    );
    drain(&mut h).unwrap();
    assert!(fill_ops(&events(&h)) > 0);
}

fn set_end(h: &Handle, end: u64, len: u64) {
    use super::volume::{opened, Contents};
    let mut v = volume(h);
    let live = v.live_file();
    let entry = v.files.get_mut(&live).unwrap();
    opened(&entry.file, &entry.path)
        .unwrap()
        .set_len(len)
        .unwrap();
    let Contents::Log(log) = &mut entry.contents else {
        unreachable!()
    };
    (log.physical, log.durable, log.allocated) = (end, end, len);
    entry.length = Some(len);
}

#[test]
fn the_fill_length_is_clipped_to_the_room_and_its_ceiling() {
    use super::log::{STEP, WAIT};
    if AHEAD == 0 {
        return;
    }
    for (end, length, limit) in [
        (640 << 10, 2 * STEP, 2 * STEP),
        (WAIT - 768 * 1024, WAIT, WAIT),
    ] {
        let (_root, _host, mut h) = fixture();
        put(&mut h, 1, 50, Durability::Strict);
        assert_eq!(h.maintain(), Ok(true));
        if end < STEP {
            drain(&mut h).unwrap();
        }
        set_end(&h, end, length);
        let mut v = volume(&h);
        v.begin(false).unwrap();
        for _ in 0..3 {
            if !v.owes_fill() {
                break;
            }
            let _ = v.fill();
        }
        assert_eq!(
            v.log(v.live_file()).unwrap().allocated,
            limit,
            "fill grew past the clipped target at {end} B"
        );
    }
}

#[test]
fn a_fill_turn_ends_the_light_request_streak() {
    if AHEAD == 0 {
        return;
    }
    let (_root, _host, mut h) = fixture();
    put(&mut h, 1, 50, Durability::Strict);
    assert_eq!(h.maintain(), Ok(true));
    volume(&h).set_fill_due();
    assert!((0..8).all(|_| h.jump(false)));
    assert!(!h.jump(false));
    assert_eq!(h.maintain(), Ok(true));
    assert!(
        h.jump(false),
        "a fill turn left the eight-request streak in place"
    );
    let turn = events(&h);
    assert!(fill_ops(&turn) == 1 && matches!(turn.last(), Some(NativeOp::Sync(_))));
    put(&mut h, 2, 50, Durability::Strict);
    let reply = events(&h);
    assert_eq!(
        reply
            .iter()
            .filter(|op| matches!(op, NativeOp::Sync(_)))
            .count(),
        1
    );
    assert_eq!(fill_ops(&reply), 0);
}

fn move_log(h: &Handle, number: u32, waits: bool) -> Result<(), Refusal> {
    let mut v = volume(h);
    v.begin(false)?;
    v.replace_for_record = waits;
    let moved = v.compact_log(number, true).map_err(host_error);
    v.settle(false, moved)
}

#[test]
fn a_staged_log_checks_space_for_zeros_as_well_as_contents() {
    if AHEAD == 0 {
        return;
    }
    let (_root, host, mut h) = fixture();
    put(&mut h, 1, 40 << 10, Durability::Strict);
    // The original replacement fits in one step, with just 256 KiB left afterwards.
    host.medium.borrow_mut().free = Some(super::log::STEP + FILL / 2);
    let number = volume(&h).next;
    events(&h);
    move_log(&h, number, false).expect("optional zeros blocked replacement");
    assert_eq!(
        fill_ops(&events(&h)),
        0,
        "the staged log wrote zeros without space for them"
    );
    assert_eq!(volume(&h).live_file(), number);
    assert_eq!(h.get(&key(1)).unwrap(), Some(value(1, 40 << 10)));
}

#[test]
fn a_failed_staged_barrier_leaves_the_old_refusal_and_no_room_on_retry() {
    if AHEAD == 0 {
        return;
    }
    let (_root, host, mut h) = fixture();
    put(&mut h, 1, 50, Durability::Strict);
    host.medium.borrow_mut().free = Some(0);
    let _ = drain(&mut h);
    assert!(!volume(&h).owes_fill());
    host.medium.borrow_mut().free = None;
    let number = volume(&h).next;
    volume(&h)
        .names
        .inject(|op| matches!(op, NativeOp::Sync(_)).then_some(io::ErrorKind::Other));
    assert!(
        move_log(&h, number, false).is_err(),
        "the staged header sync must fail the replacement"
    );
    let reenabled = volume(&h).owes_fill();
    move_log(&h, number, true).unwrap();
    assert_eq!(
        (reenabled, room(&h).1),
        (false, room(&h).0),
        "failed staging re-enabled the old fill or a retry inherited unwritten room",
    );
}

#[test]
fn a_failed_zeros_only_barrier_leaves_the_writer_live() {
    if AHEAD == 0 {
        return;
    }
    let (_root, _host, mut h) = fixture();
    put(&mut h, 1, 50, Durability::Strict);
    assert_eq!(h.maintain(), Ok(true));
    volume(&h).set_fill_due();
    let written = room(&h).1;
    volume(&h)
        .names
        .inject(|op| matches!(op, NativeOp::Sync(_)).then_some(io::ErrorKind::Other));
    h.take_io();
    assert!(
        h.maintain().is_ok(),
        "a speculative barrier failed maintenance"
    );
    assert_eq!(h.take_io().sync_calls, 1);
    assert_eq!(room(&h).1, written);
    put(&mut h, 2, 50, Durability::Strict);
    assert_eq!(h.get(&key(2)).unwrap(), Some(value(2, 50)));
}

#[test]
fn nine_small_groups_resume_filling_after_each_large_group() {
    if AHEAD == 0 {
        return;
    }
    let (_root, _host, mut h) = fixture();
    let (mut fills, mut bytes) = (0, 0);
    for group in 0..10 {
        let first = group * 10 + 1;
        let before = h.witnesses();
        put(&mut h, first, 80 << 10, Durability::Strict);
        drain(&mut h).unwrap();
        assert_eq!(
            h.witnesses().fill_bytes,
            before.fill_bytes,
            "large strict group filled room before the next small group"
        );
        for n in first + 1..first + 10 {
            put(&mut h, n, 50, Durability::Strict);
            drain(&mut h).unwrap();
            assert!(!volume(&h).owes_fill());
        }
        let after = h.witnesses();
        fills += after.fills - before.fills;
        bytes += after.fill_bytes - before.fill_bytes;
    }
    assert!(fills > 0);
    println!("10 large and 90 small, paced: {fills} fill barriers and {bytes} B of fills");
}

#[test]
fn a_small_strict_record_does_not_enable_fills_for_its_large_group() {
    if AHEAD == 0 {
        return;
    }
    let (_root, _host, mut h) = fixture();
    put(&mut h, 1, 60 << 10, Durability::Relaxed);
    put(&mut h, 2, 8 << 10, Durability::Strict);
    drain(&mut h).unwrap();
    assert_eq!(
        h.witnesses().fill_bytes,
        0,
        "the group exceeds the copy limit"
    );
    put(&mut h, 3, 50, Durability::Strict);
    drain(&mut h).unwrap();
    assert!(h.witnesses().fill_bytes > 0);
}

#[test]
fn a_failed_staged_zero_write_leaves_room_for_replacement() {
    if AHEAD == 0 {
        return;
    }
    let (_root, _host, mut h) = fixture();
    put(&mut h, 1, 50, Durability::Strict);
    assert_eq!(h.maintain(), Ok(true));
    volume(&h).names.inject(|op| match op {
        NativeOp::Write(_, _, bytes) if bytes.iter().all(|&b| b == 0) => Some(io::ErrorKind::Other),
        _ => None,
    });
    let number = volume(&h).next;
    move_log(&h, number, false).expect("optional zeros refused a replacement that fits");
    assert_eq!(volume(&h).live_file(), number);
    let (physical, filled) = room(&h);
    assert_eq!(filled, physical);
    assert_eq!(h.get(&key(1)).unwrap(), Some(value(1, 50)));
}

/// Whether a strict commit of one row of `size` bytes writes its group twice: the largest
/// such group is the largest that enables fills.
fn copied(size: usize) -> bool {
    let (_root, _host, mut h) = fixture();
    put(&mut h, 1, 300, Durability::Strict);
    let (before, _) = room(&h);
    put(&mut h, 1, size, Durability::Strict);
    room(&h).0 - before >= 2 * size as u64
}

/// A store with no runs keeps less room than `AHEAD`, yet after any idle its room holds
/// the largest group that enables fills, written with its copy: in the same session, as
/// the first commit after a close, and as the first after a stop, whose open writes the
/// old session's floor first. What each takes from the end the idle left is at most half
/// of `LEAST`, the least room an idle leaves. Room chosen from a one-row commit is refused.
#[test]
fn a_small_store_keeps_room_for_the_largest_copied_group() {
    if AHEAD == 0 {
        return;
    }
    let (mut lo, mut hi) = (1 << 10, exact_store_web::native::COPY_LIMIT);
    assert!(copied(lo) && !copied(hi));
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        *if copied(mid) { &mut lo } else { &mut hi } = mid;
    }
    let largest = lo;
    let check = |seed: Seed| -> Result<(), String> {
        for start in ["same session", "after a close", "after a stop"] {
            let (root, host, mut h) = fixture();
            h.seed_fill(seed);
            for n in 1..=3 {
                put(&mut h, n, 300, Durability::Strict);
                drain(&mut h).unwrap();
            }
            let (idle, filled) = room(&h);
            if filled - idle > LEAST {
                return Err(format!("{filled} - {idle} B of room exceeds {LEAST}"));
            }
            match start {
                "after a close" => {
                    host.close(h).unwrap();
                    h = host.open(root.path(), 1).unwrap();
                }
                "after a stop" => {
                    drop(h);
                    h = host.open_next(root.path()).unwrap().0;
                }
                _ => {}
            }
            h.seed_fill(seed);
            let (_, filled) = room(&h);
            put(&mut h, 4, largest, Durability::Strict);
            let (end, _) = room(&h);
            if end > filled {
                return Err(format!(
                    "{start}: a copied group of {largest} B ended at {end}, past the room's {filled}"
                ));
            }
            assert_eq!(h.get(&key(4)).unwrap(), Some(value(4, largest)));
            println!("{start}: {} B from the idle's end", end - idle);
            assert!(end - idle <= LEAST / 2, "{start}: {} B", end - idle);
        }
        Ok(())
    };
    check(Seed::None).unwrap();
    let refused = check(Seed::CommonRoom).unwrap_err();
    println!(
        "largest copied value {largest} B; room {LEAST} B; common-case room refused: {refused}"
    );
}

/// The room a fill keeps, by what the store holds: before a flush has published a run,
/// the power of two at or above the log's appended end, at least `LEAST` and at most
/// `AHEAD`; once a run exists, `AHEAD` however short the log.
#[test]
fn the_room_follows_the_log_until_the_first_run() {
    use super::log::STEP;
    use super::volume::Contents;
    if AHEAD == 0 {
        return;
    }
    let room_after_idle = |h: &mut Handle| {
        let mut v = volume(h);
        v.begin(false).unwrap();
        for _ in 0..8 {
            if !v.owes_fill() {
                break;
            }
            assert!(v.fill().unwrap());
        }
        let log = v.log(v.live_file()).unwrap();
        v.filled() - log.physical.next_multiple_of(UNIT as u64)
    };
    for (end, want) in [
        (64 << 10, LEAST),
        (300 << 10, 512 << 10),
        (700 << 10, AHEAD),
        (3 << 20, AHEAD),
    ] {
        let (_root, _host, mut h) = fixture();
        put(&mut h, 1, 50, Durability::Strict);
        drain(&mut h).unwrap();
        set_end(&h, end, (end + AHEAD).next_multiple_of(STEP));
        {
            let mut v = volume(&h);
            let live = v.live_file();
            let Contents::Log(log) = &mut v.files.get_mut(&live).unwrap().contents else {
                unreachable!();
            };
            log.fill_end = 0;
        }
        assert_eq!(
            room_after_idle(&mut h),
            want,
            "room at an appended end of {end} B"
        );
    }
    let options = super::Options {
        freeze_bytes: 4 << 10,
        ..Default::default()
    };
    let root = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(PARTITION, options);
    let mut h = host.create(root.path(), 11, 1).unwrap();
    // A freeze every few rows; the rows after the first run's flush are strict and synced.
    for n in 1..=8 {
        put(&mut h, n, 1000, Durability::Strict);
        drain(&mut h).unwrap();
    }
    assert!(!volume(&h).layout.files.is_empty(), "no run was published");
    let (end, filled) = room(&h);
    let kept = filled.saturating_sub(end);
    println!("a store with runs keeps {kept} B of room");
    assert!(kept > FILL, "a store with runs kept {kept} B of room");
}

/// The least room an idle leaves without owing a fill is half the room and one unit: the
/// owed test is `>=` half. Three small rows and an idle, then one uncopied group and copied
/// two-unit groups that use the room down to exactly that, then the idle. Answers the
/// store's handle and the appended end and written end that idle left.
fn least_idle(root: &std::path::Path, host: &NativeDirectory) -> (Handle, u64, u64) {
    let mut h = host.create(root, 11, 1).unwrap();
    let units = |a: u64, b: u64| (b - a) / UNIT as u64;
    let mut room_units = 0;
    for n in 1..=3 {
        put(&mut h, n, 300, Durability::Strict);
        drain(&mut h).unwrap();
        if n == 1 {
            let (end, filled) = room(&h);
            room_units = units(end, filled);
        }
    }
    let (end, filled) = room(&h);
    let target = room_units / 2 + 1;
    let mut used = units(end, filled) - target;
    let want = if (used - 17) % 2 == 0 { 17 } else { 18 };
    let before = room(&h).0;
    put(
        &mut h,
        10,
        if want == 17 { 66_000 } else { 70_500 },
        Durability::Strict,
    );
    let wide = units(before, room(&h).0);
    assert_eq!(wide, want, "the uncopied group took {wide} units");
    used -= wide;
    for n in 0..used / 2 {
        let before = room(&h).0;
        put(&mut h, 20 + n as u32, 300, Durability::Strict);
        assert_eq!(units(before, room(&h).0), 2);
    }
    drain(&mut h).unwrap();
    let (end, filled) = room(&h);
    assert_eq!(units(end, filled), target, "the idle filled again");
    (h, end, filled)
}

/// After the least idle the largest copied group still lands in written room, in the same
/// session, after a close and after a stop (whose open writes the old floor first). `LEAST`
/// is two units above the least that holds: seeded to that least less a unit's pair
/// (262,144 B), the group lands past the room after a close and after a stop.
#[test]
fn the_largest_copied_group_fits_after_the_least_idle() {
    if AHEAD == 0 {
        return;
    }
    let largest = 65_190;
    assert!(copied(largest) && !copied(largest + 64));
    for start in ["same session", "after a close", "after a stop"] {
        let root = tempfile::tempdir().unwrap();
        let host = NativeDirectory::new(PARTITION, Default::default());
        let (mut h, idle, idle_filled) = least_idle(root.path(), &host);
        match start {
            "after a close" => {
                host.close(h).unwrap();
                h = host.open(root.path(), 1).unwrap();
            }
            "after a stop" => {
                drop(h);
                h = host.open_next(root.path()).unwrap().0;
            }
            _ => {}
        }
        let (_, filled) = room(&h);
        put(&mut h, 1_000, largest, Durability::Strict);
        let (end, _) = room(&h);
        println!(
            "{start}: the idle left {} B written; the group took {} B and left {} B",
            idle_filled - idle,
            end - idle,
            filled.saturating_sub(end)
        );
        assert!(
            end <= filled,
            "{start}: the group ended at {end}, past {filled}"
        );
        assert_eq!(h.get(&key(1_000)).unwrap(), Some(value(1_000, largest)));
    }
}

/// A strict group wider than the copy limit suspends fills until it is witnessed, so the
/// idle after it fills nothing, and the largest copied group after that idle can land past
/// the written room: the least room holds after an idle that follows copied groups only.
#[test]
fn after_a_wide_group_an_idle_does_not_restore_the_room() {
    if AHEAD == 0 {
        return;
    }
    let (_root, _host, mut h) = fixture();
    for n in 1..=3 {
        put(&mut h, n, 300, Durability::Strict);
        drain(&mut h).unwrap();
    }
    put(&mut h, 4, 150_000, Durability::Strict);
    drain(&mut h).unwrap();
    let (_, filled) = room(&h);
    put(&mut h, 5, 65_190, Durability::Strict);
    let (end, _) = room(&h);
    println!(
        "after a 150,000 B group and an idle the copied group ends {} B past",
        end - filled
    );
    assert!(end > filled, "the copied group stayed in written room");
}

/// A store whose session has not swept, with a strict row past its room and a name no root
/// gives in its directory, or in the partition where `partition`: a bulk request held for
/// the room, and the path of the directory the sweep removes from.
fn unswept_with_an_orphan(
    partition: bool,
) -> (tempfile::TempDir, NativeDirectory, Handle, PathBuf) {
    let (root, host, mut h) = fixture();
    put(&mut h, 1, 300, Durability::Strict);
    host.close(h).unwrap();
    let mut h = host.open_next(root.path()).unwrap().0;
    put(&mut h, 2, 300, Durability::Strict);
    let mut dir = volume(&h).dir.clone();
    std::fs::write(dir.join("r900"), b"").unwrap();
    if partition {
        dir = root.path().to_owned();
        let stale = dir.join("00000000000000000000000000000001.stage");
        std::fs::create_dir(&stale).unwrap();
        std::fs::write(stale.join("0"), b"").unwrap();
    }
    // The fill is owed before the session's sweep: a burst of light requests, which go
    // ahead of owed slices, still gets its first worker call.
    assert!(!volume(&h).swept && volume(&h).room_short());
    assert!(h.commit_held(0, 0));
    events(&h);
    (root, host, h, dir)
}
fn first(ops: &[NativeOp], f: impl Fn(&NativeOp) -> bool) -> Option<usize> {
    ops.iter().position(f)
}
fn zeros(op: &NativeOp) -> bool {
    matches!(op, NativeOp::Write(_, _, b) if !b.is_empty() && b.iter().all(|v| *v == 0))
}

/// The session's first worker call is the fill a held bulk request waits for: it removes
/// what no root names, syncs the directory, and only then writes zeros. Seeded: a sweep
/// after the zero write, or none, fails the order.
#[test]
fn a_held_request_s_fill_sweeps_and_syncs_before_its_zeros() {
    if AHEAD == 0 {
        return;
    }
    let (_root, _host, mut h, dir) = unswept_with_an_orphan(false);
    assert_eq!(h.maintain(), Ok(true));
    let ops = events(&h);
    let unlink = first(
        &ops,
        |op| matches!(op, NativeOp::Unlink(p) if p.ends_with("r900")),
    );
    let sync = first(&ops, |op| matches!(op, NativeOp::Directory(p) if *p == dir));
    let write = first(&ops, zeros);
    assert!(write.is_some(), "the first worker call wrote no zeros");
    assert!(
        unlink < sync && sync < write,
        "unlink {unlink:?}, directory sync {sync:?}, zero write {write:?}"
    );
    assert_eq!(h.get(&key(2)).unwrap(), Some(value(2, 300)));
}

/// A sweep whose directory sync fails is the worker call's failure: the call writes no zero
/// and stages nothing, and the next call syncs the directory before its zeros, though no
/// name is left to remove; the same handle then comes to rest. So for the incarnation's
/// directory and for the partition's. Seeded: a fill that discards the sweep's error
/// writes zeros in the failed call; a retry that rescans without the owed sync writes
/// them unsynced.
#[test]
fn a_failed_sweep_sync_ends_the_call_and_is_owed_at_the_retry() {
    if AHEAD == 0 {
        return;
    }
    for partition in [false, true] {
        failed_sweep_sync(partition);
    }
}
fn failed_sweep_sync(partition: bool) {
    let (_root, _host, mut h, dir) = unswept_with_an_orphan(partition);
    let target = dir.clone();
    volume(&h).names.inject(move |op| {
        matches!(op, NativeOp::Directory(p) if *p == target).then_some(io::ErrorKind::Other)
    });
    assert!(h.maintain().is_err(), "the failed sweep was not the call's");
    let ops = events(&h);
    assert_eq!(first(&ops, zeros), None, "the failed call wrote zeros");
    assert!(!volume(&h).swept);
    assert!(h.commit_held(0, 0));
    assert_eq!(h.maintain(), Ok(true));
    let ops = events(&h);
    let sync = first(&ops, |op| matches!(op, NativeOp::Directory(p) if *p == dir));
    let write = first(&ops, zeros);
    assert!(
        sync.is_some() && sync < write,
        "partition {partition}: directory sync {sync:?}, zero write {write:?}"
    );
    drain(&mut h).unwrap();
    assert_eq!(h.get(&key(2)).unwrap(), Some(value(2, 300)));
}

/// A sweep's directory sync the system denies is answered `AccessDenied` by the worker call
/// that made it, and the store reads and fills again after it.
#[test]
fn a_denied_sweep_sync_keeps_its_name() {
    if AHEAD == 0 {
        return;
    }
    let (_root, _host, mut h, dir) = unswept_with_an_orphan(false);
    volume(&h).names.inject(move |op| {
        matches!(op, NativeOp::Directory(p) if *p == dir).then_some(io::ErrorKind::PermissionDenied)
    });
    let denied = h.maintain();
    assert!(
        matches!(denied, Err(Refusal::AccessDenied(_))),
        "a denied sweep answered {denied:?}"
    );
    assert_eq!(h.get(&key(2)).unwrap(), Some(value(2, 300)));
    assert!(h.commit_held(0, 0));
    assert_eq!(h.maintain(), Ok(true));
    drain(&mut h).unwrap();
    assert_eq!(h.get(&key(1)).unwrap(), Some(value(1, 300)));
}

/// A frozen table waiting for its flush, eight spares of the earlier session in the
/// directory, and the first worker call's directory sync failing once: the call fails, no
/// spare is advertised without its file, and the same handle finishes its flush.
#[test]
fn a_failed_first_sweep_leaves_the_handle_able_to_flush() {
    let root = tempfile::tempdir().unwrap();
    let options = Options {
        freeze_bytes: 64 << 10,
        ..Default::default()
    };
    let host = NativeDirectory::new(PARTITION, options);
    let mut h = host.create(root.path(), 11, 1).unwrap();
    put(&mut h, 1, 72_000, Durability::Strict);
    while h.layout_counts().stagings == 0 {
        h.maintain().unwrap();
    }
    let dir = volume(&h).dir.clone();
    put(&mut h, 2, 300, Durability::Strict);
    drop(h);
    let mut h = host.open_next(root.path()).unwrap().0;
    put(&mut h, 3, 300, Durability::Strict);
    let names = |d: &std::path::Path| {
        let names = d.read_dir().unwrap().flatten();
        names
            .filter(|e| e.file_name().to_string_lossy().starts_with('r'))
            .count()
    };
    assert!(names(&dir) > 0, "no spare of the earlier session");
    let target = dir.clone();
    volume(&h).names.inject(move |op| {
        matches!(op, NativeOp::Directory(p) if *p == target).then_some(io::ErrorKind::Other)
    });
    assert!(h.maintain().is_err());
    let spares: Vec<u32> = h.staged_spares().into_iter().flatten().flatten().collect();
    let absent: Vec<_> = (spares.iter())
        .filter(|s| !dir.join(format!("r{s}")).exists())
        .collect();
    assert!(
        absent.is_empty(),
        "spares advertised without files: {absent:?}"
    );
    drain(&mut h).unwrap();
    for (n, size) in [(1, 72_000), (2, 300), (3, 300)] {
        assert_eq!(h.get(&key(n)).unwrap(), Some(value(n, size)));
    }
}
