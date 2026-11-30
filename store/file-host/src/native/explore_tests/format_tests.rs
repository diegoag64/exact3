//! What the root carries in place of a manifest file (LLP 1172.026.004.002.003 §4, §15): a
//! store of header version 2 is refused at open with nothing written; no operation of a
//! creation, a freeze, a clean open, a recovery or maintenance names a manifest; and after
//! a cut at any operation of a freeze, no file the store makes takes a number below the
//! next file number of the root its open selected, a cut that returns a retired file's name
//! among them (§10).
use super::super::volume::own_name;
use super::readers_tests::{layout_host, window_tests::decode};
use super::*;

/// A store written by `main`'s code before the root carried the next file number: a
/// relaxed row, then a strict one, under header version 2 with its manifest file `m1`.
const VERSION_TWO: &str = include_str!("../../../tests/fixtures/format-2/version-2.txt");

/// Every file of a tree with its inode and bytes, and every directory, in order.
fn listing(root: &Path) -> (Vec<(PathBuf, u64, Vec<u8>)>, Vec<PathBuf>) {
    let mut t = Tree::take(root);
    t.files.sort();
    t.folders.sort();
    (t.files, t.folders)
}

/// The open of the version 2 store under `defect`: refused `UnsupportedFormat { version:
/// 2 }`, and the tree, names, inodes and bytes, as it was.
fn version_two(defect: Defect) -> Result<String, String> {
    let root = materialize(&decode(VERSION_TWO));
    let before = listing(root.path());
    let host = NativeDirectory::new(PARTITION, Default::default());
    host.medium.borrow_mut().defect = defect;
    let answer = host.open(root.path(), 2).map(drop);
    if listing(root.path()) != before {
        return Err(format!("the open answered {answer:?} and changed the tree"));
    }
    match answer {
        Err(Refusal::UnsupportedFormat { version: 2 }) => Ok(format!(
            "refused UnsupportedFormat {{ version: 2 }}; {} files unchanged",
            before.0.len()
        )),
        other => Err(format!("the open of a version 2 store answered {other:?}")),
    }
}

#[test]
fn a_store_of_version_two_is_refused_with_nothing_written() {
    println!("{}", version_two(Defect::None).unwrap());
    let seeded = version_two(Defect::VersionUnchecked).unwrap_err();
    assert!(seeded.contains("answered Err(CannotRecover"), "{seeded}");
    println!("seed VersionUnchecked: {seeded}");
}

/// The prior format is recognized before either decoder judges the slot count.
#[test]
fn a_store_of_version_three_is_refused_with_nothing_written() {
    let image = decode(include_str!(
        "../../../tests/fixtures/format-2/version-3.txt"
    ));
    let root = materialize(&image);
    let before = listing(root.path());
    let (selector, files) = super::super::cuts_tests::selected(&image).unwrap();
    let host = NativeDirectory::new(PARTITION, Default::default());
    let writer = host.open(root.path(), 2).map(drop);
    let reader = read_native(PARTITION, &selector, &files);
    assert_eq!(listing(root.path()), before);
    assert_eq!(
        (writer, reader),
        (
            Err(Refusal::UnsupportedFormat { version: 3 }),
            Outcome::Unsupported { format: 3 },
        ),
    );
    println!(
        "version 3 refused by both opens; {} files unchanged",
        before.0.len()
    );
}

/// Captures the call that changes the engine's live log below the replacement boundary.
fn freeze_work(defect: Defect) -> Result<(), String> {
    let host = layout_host();
    let root = tempfile::tempdir().unwrap();
    let mut h = host.create(root.path(), 11, 1).unwrap();
    while h.maintain().unwrap() {}
    let row = Batch::new([Operation::Put(b"row".to_vec(), vec![7; 50])]).unwrap();
    h.commit(&row, Durability::Strict).unwrap();
    let old = engine_live(&h);
    let Disk::Two(volume) = &h.disk.clone() else {
        unreachable!()
    };
    host.medium.borrow_mut().defect = defect;
    loop {
        h.take_io();
        events(&h);
        let generation = volume.borrow().root.generation;
        let more = h.maintain().map_err(|e| format!("{e:?}"))?;
        if engine_live(&h) != old {
            let io = h.take_io();
            let made = events(&h)
                .iter()
                .filter(|op| matches!(op, NativeOp::Create(..)))
                .count();
            let roots = volume.borrow().root.generation - generation;
            let counts = (made, roots, io.sync_calls, io.directory_syncs);
            return if counts == (0, 0, 0, 0) {
                Ok(())
            } else {
                Err(format!(
                    "freeze made {made} files, {roots} roots, {} barriers and {} directory syncs",
                    io.sync_calls, io.directory_syncs
                ))
            };
        }
        assert!(more, "maintenance stopped before the freeze");
    }
}

#[test]
fn a_freeze_below_the_replacement_boundary_writes_no_file_root_or_barrier() {
    freeze_work(Defect::None).unwrap();
    let refusal = freeze_work(Defect::FreezeSyncs).unwrap_err();
    assert!(
        refusal.contains("0 files, 1 roots, 3 barriers"),
        "{refusal}"
    );
    println!("seed FreezeSyncs: {refusal}");
}

/// The close's synced head stays readable while two later strict commits write heads.
fn close_head_cuts(defect: Defect) -> Result<usize, String> {
    let host = NativeDirectory::new(PARTITION, Default::default());
    let root = tempfile::tempdir().unwrap();
    let put = |n| Batch::new([Operation::Put(vec![n], vec![n; 50])]).unwrap();
    let mut h = host.create(root.path(), 11, 1).unwrap();
    h.commit(&put(1), Durability::Strict).unwrap();
    host.close(h).unwrap();
    let mut h = host.open(root.path(), 1).unwrap();
    let base = Tree::take(root.path());
    events(&h);
    host.medium.borrow_mut().defect = defect;
    h.commit(&put(2), Durability::Strict).unwrap();
    h.commit(&put(3), Durability::Strict).unwrap();
    let ops = events(&h);
    let mut model = base.model();
    let mut count = 0;
    let mut refusal = None;
    for (operation, next) in ops
        .iter()
        .filter(|op| op.changes())
        .map(Some)
        .chain([None])
        .enumerate()
    {
        model.images(root.path(), |image| {
            count += 1;
            let (selector, files) = super::super::cuts_tests::selected(&image).unwrap();
            let answer = exact_store_reader::read_native_synced(PARTITION, &selector, &files);
            if !matches!(&answer, Outcome::Store(s) if s.last_commit >= 1) && refusal.is_none() {
                refusal = Some(format!(
                    "close's synced head lost at operation {operation}, image {count}: {answer:?}"
                ));
            }
        });
        if let Some(op) = next {
            model.step(op);
        }
    }
    refusal.map_or(Ok(count), Err)
}

#[test]
fn cuts_of_commits_after_a_close_keep_the_closes_synced_head() {
    println!(
        "{} images keep the close's head",
        close_head_cuts(Defect::None).unwrap()
    );
    let refusal = close_head_cuts(Defect::HeadOverSynced).unwrap_err();
    assert!(refusal.starts_with("close's synced head lost"), "{refusal}");
    println!("seed HeadOverSynced: {refusal}");
}

pub(super) fn replacement_host() -> NativeDirectory {
    NativeDirectory::new(
        PARTITION,
        Options {
            freeze_bytes: 2 << 20,
            ..Default::default()
        },
    )
}

fn large_row(n: u8, bytes: usize) -> Batch {
    Batch::new([Operation::Put(vec![1], vec![n; bytes])]).unwrap()
}

/// Commits a durable prefix just below 8 MiB. Answers the relaxed row that crosses it.
pub(super) fn before_replacement(host: &NativeDirectory, dir: &Path) -> (Handle, u64, Batch) {
    let mut h = host.create(dir, 11, 1).unwrap();
    for n in 1..=3 {
        h.commit(&large_row(n, 2600 << 10), Durability::Strict)
            .unwrap();
        // Run the work from this offer while the next input is still queued.
        loop {
            h.service.waits.set(true);
            if !h.maintain().unwrap() {
                break;
            }
        }
        assert_eq!(h.log_occupancy().0, 0);
    }
    let old = h.witnesses().live;
    let Disk::Two(volume) = &h.disk.clone() else {
        unreachable!()
    };
    let physical = || volume.borrow().log(old).unwrap().physical;
    let mut acknowledged = 3;
    while physical() + 2 * UNIT as u64 <= 8 << 20 {
        h.commit(&large_row(4, 50), Durability::Strict).unwrap();
        acknowledged += 1;
    }
    let below = physical();
    assert!(below <= 8 << 20);
    let tail = ((8 << 20) - below) as usize + 512;
    (h, acknowledged, large_row(5, tail))
}

/// A relaxed group crosses 8 MiB. A cut can drop it until replacement syncs the old
/// file, but once the replacement root lands its frozen end must be readable.
fn replacement_cuts(defect: Defect) -> Result<(usize, usize), String> {
    use super::readers_tests::judge_tests::{independent, synced, writer_leg, Scratch, Seed};
    let host = replacement_host();
    let root = tempfile::tempdir().unwrap();
    let (mut h, acknowledged, tail) = before_replacement(&host, root.path());
    let old = h.witnesses().live;
    let base = Tree::take(root.path());
    events(&h);
    h.commit(&tail, Durability::Relaxed).unwrap();
    let commit = events(&h);
    let Disk::Two(volume) = &h.disk.clone() else {
        unreachable!()
    };
    assert!(volume.borrow().log(old).unwrap().physical > 8 << 20);
    host.medium.borrow_mut().defect = defect;
    let mut model = base.model();
    for op in &commit {
        model.step(op);
    }
    let replace = loop {
        let more = h.maintain().map_err(|e| format!("{e:?}"))?;
        let ops = events(&h);
        if h.witnesses().live != old {
            break ops;
        }
        for op in &ops {
            model.step(op);
        }
        assert!(more, "the 8 MiB freeze must replace");
    };
    let new = volume.borrow().root;
    assert_eq!(new.files[0], old);
    assert!(new.end > 8 << 20);
    let mut count = 0;
    let mut second = 0;
    let mut refusal = None;
    let mut most_read = 0;
    let mut scratch = Scratch::new();
    let mut reopened = BTreeSet::new();
    let mut restarted = Scratch::new();
    for (operation, next) in replace
        .iter()
        .filter(|op| op.changes())
        .map(Some)
        .chain([None])
        .enumerate()
    {
        model.images(root.path(), |image| {
            count += 1;
            if refusal.is_some() {
                return;
            }
            let place = format!("replacement operation {operation}, image {count}");
            let Ok((rows, commit)) = independent(&image).inspect_err(|e| {
                refusal = Some(format!("{place}: {e}"));
            }) else {
                return;
            };
            if !(acknowledged..=acknowledged + 1).contains(&commit) {
                refusal = Some(format!("{place}: independent reader returned commit {commit}"));
                return;
            }
            if !synced(&image, Seed::None).is_ok_and(|v| (acknowledged..=commit).contains(&v.1)) {
                refusal = Some(format!("{place}: concurrent reader did not read its prefix"));
                return;
            }
            NativeDirectory::take_work();
            let writer = writer_leg(&image, &replacement_host(), Seed::None, &mut scratch, false);
            most_read = most_read.max(NativeDirectory::take_work().by[4].read_bytes);
            if writer.reading.as_ref() != Ok(&rows) || writer.commit != Some(commit) || !writer.broken.is_empty() {
                refusal = Some(format!("{place}: writer disagrees with the independent reader"));
                return;
            }
            let open = &writer.ops[..writer.opened];
            let remade = open.iter().any(|op| matches!(op, NativeOp::Create(..)));
            if defect == Defect::None && open.iter().any(NativeOp::changes) && reopened.insert(remade) {
                let before = writer.before.unwrap();
                let mut model = before.model();
                let expected = Ok((rows, commit));
                for (step, next) in open.iter().filter(|op| op.changes()).map(Some).chain([None]).enumerate() {
                    model.images(&before.root, |image| {
                        second += 1;
                        if refusal.is_some() {
                            return;
                        }
                        let reader = independent(&image);
                        let advertised = synced(&image, Seed::None);
                        NativeDirectory::take_work();
                        let leg = writer_leg(&image, &replacement_host(), Seed::None, &mut restarted, false);
                        most_read = most_read.max(NativeDirectory::take_work().by[4].read_bytes);
                        if reader != expected
                            || !advertised.is_ok_and(|v| (acknowledged..=commit).contains(&v.1))
                            || leg.reading.as_ref() != expected.as_ref().map(|v| &v.0)
                            || leg.commit != Some(commit)
                            || !leg.broken.is_empty()
                        {
                            refusal = Some(format!("{place}, second cut at step {step}, image {second}: a reader lost a row"));
                        }
                    });
                    if let Some(op) = next {
                        model.step(op);
                    }
                }
            }
        });
        if let Some(op) = next {
            model.step(op);
        }
    }
    if most_read > 24 << 20 {
        return Err(format!("read {most_read} physical log bytes, above 24 MiB"));
    }
    if refusal.is_none() && defect == Defect::None && reopened.len() != 2 {
        return Err("the replacement cuts missed certification or recovery".into());
    }
    println!("largest log read {most_read} B over {count} first and {second} second images");
    refusal.map_or(Ok((count, second)), Err)
}

#[test]
#[ignore = "the 8 MiB replacement's operations and sector masks, hourly"]
fn replacement_cuts_witness_the_frozen_end_before_the_root() {
    let (first, second) = replacement_cuts(Defect::None).unwrap();
    println!("{first} first and {second} second images keep replacement's frozen end");
    let refusal = replacement_cuts(Defect::FrozenEndUncovered).unwrap_err();
    assert!(
        refusal.contains("image") && refusal.contains("CannotRecover"),
        "{refusal}"
    );
    println!("seed FrozenEndUncovered: {refusal}");
}

#[test]
fn a_replacement_without_space_refuses_before_covering_the_old_file() {
    let host = replacement_host();
    let root = tempfile::tempdir().unwrap();
    let (mut h, _, tail) = before_replacement(&host, root.path());
    h.commit(&tail, Durability::Relaxed).unwrap();
    let before = listing(root.path());
    host.medium.borrow_mut().free = Some(0);
    assert_eq!(h.maintain(), Err(Refusal::Full));
    assert_eq!(h.get(&[1]).unwrap().unwrap().first(), Some(&5));
    assert!(
        listing(root.path()) == before,
        "the refused replacement changed the tree"
    );
    host.medium.borrow_mut().free = None;
    let old = h.witnesses().live;
    for _ in 0..100 {
        assert!(h.maintain().unwrap());
        if h.witnesses().live != old {
            return;
        }
    }
    panic!("replacement did not resume after space returned");
}

#[test]
fn damage_to_a_flushed_record_is_outside_the_selected_segments() {
    use super::readers_tests::judge_tests::{
        damaged, independent, synced, writer_leg, Scratch, Seed,
    };
    use exact_store_web::native::{read_head, HEADS};
    let host = layout_host();
    let dir = tempfile::tempdir().unwrap();
    let mut h = host.create(dir.path(), 11, 1).unwrap();
    h.commit(&large_row(1, 80_000), Durability::Strict).unwrap();
    while h.maintain().unwrap() {}
    host.close(h).unwrap();
    let image = Tree::take(dir.path()).image();
    let s = read_selector(&image["selector"]).unwrap();
    let prefix = format!("{:032x}/", s.store);
    let slots_name = prefix.clone() + "0";
    let slots = read_slots(&image[&slots_name], s.store).unwrap();
    let current = slots.root;
    let old = slots
        .roots
        .iter()
        .flatten()
        .filter(|r| r.files[1] == current.files[1] && r.frames[1] < current.frames[1])
        .max_by_key(|r| r.generation)
        .unwrap();
    let log = prefix + &old.log_name(1);
    let at = old.frames[1] as usize + 3 * UNIT;
    assert!(at + UNIT <= current.frames[1] as usize);
    let whole = independent(&image).unwrap();
    assert_eq!(whole.1, 1);
    let mut scratch = Scratch::new();
    for offset in [old.frames[1] as usize, at] {
        let mutant = damaged(&image, &log, offset);
        assert_eq!(independent(&mutant), Ok(whole.clone()));
        assert_eq!(synced(&mutant, Seed::None), Ok(whole.clone()));
        let writer = writer_leg(&mutant, &layout_host(), Seed::None, &mut scratch, false);
        assert!(
            writer.reading.as_ref() == Ok(&whole.0)
                && writer.commit == Some(whole.1)
                && writer.broken.is_empty()
        );
    }

    let mut earlier = image;
    for (i, b) in earlier
        .get_mut(&slots_name)
        .unwrap()
        .chunks_exact_mut(UNIT)
        .enumerate()
    {
        let too_new = if i < HEADS {
            slots.roots[i].is_some_and(|r| r.generation > old.generation)
        } else {
            read_head(b, s.store).is_some_and(|h| h.root > old.generation)
        };
        if too_new {
            b.fill(0);
        }
    }
    assert!(independent(&earlier).as_ref() == Ok(&whole));
    let mutant = damaged(&earlier, &log, at);
    let refused = independent(&mutant).unwrap_err();
    assert!(refused.contains("LostFlushed"), "{refused}");
    let writer = writer_leg(&mutant, &layout_host(), Seed::None, &mut scratch, false);
    let error = writer.reading.unwrap_err();
    assert!(
        error.contains("a later barrier witnesses damage"),
        "{error}"
    );
    println!("seed earlier segment: unit {at} returns {refused} and {error}");
}

/// Small strict commits spend physical copy bytes much faster than engine record bytes.
fn extent_wait(defect: Defect) -> Result<(u64, usize), String> {
    let host = replacement_host();
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _, _) = before_replacement(&host, dir.path());
    let file = h.witnesses().live;
    let segment = h.witnesses().segment;
    let row = large_row(5, 50);
    host.medium.borrow_mut().defect = defect;
    for n in 1..=600 {
        let before = h.witnesses().extent;
        match h.commit(&row, Durability::Strict) {
            Ok(()) => {
                let extent = h.witnesses().extent;
                if extent > 12 << 20 {
                    return Err(format!("log reached {extent} B after {n} strict commits"));
                }
            }
            Err(Refusal::Busy) => {
                assert_eq!((h.witnesses().extent, before), (11 << 20, 11 << 20));
                if defect == Defect::None {
                    let bulk = crate::debt::Request::measure(&large_row(6, 66 << 10));
                    // Isolate the extent preflight from the fixture's pacing debt.
                    h.service.owed = 0;
                    assert!(!h.commit_held(0, 0));
                    assert!(h.commit_held(bulk.bytes as usize, bulk.entries as usize));
                }
                for _ in 0..100 {
                    let more = h.maintain().unwrap();
                    if h.witnesses().live != file {
                        h.commit(&row, Durability::Strict).unwrap();
                        return Ok((before, n - 1));
                    }
                    if h.witnesses().segment != segment {
                        return Err("the writer froze at 11 MiB without replacing its log".into());
                    }
                    if !more {
                        return Err("the writer waited at 11 MiB without replacing its log".into());
                    }
                }
                return Err("the replacement did not pay the extent wait".into());
            }
            Err(e) => return Err(format!("commit refused: {e:?}")),
        }
    }
    Err("no commit waited at the extent bound".into())
}

#[test]
fn admission_waits_at_eleven_mib_until_the_log_is_replaced() {
    let (before, commits) = extent_wait(Defect::None).unwrap();
    println!("{commits} strict commits before the wait at {before} B");
    let excess = extent_wait(Defect::NoExtentWait).unwrap_err();
    assert!(excess.contains("log reached"), "{excess}");
    println!("seed NoExtentWait: {excess}");
}

fn ordinary_replacement(defect: Defect) -> Result<(), String> {
    let host = replacement_host();
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _, tail) = before_replacement(&host, dir.path());
    h.commit(&tail, Durability::Relaxed).unwrap();
    let original = h.witnesses();
    host.medium.borrow_mut().defect = defect;
    for _ in 0..32 {
        let more = h.maintain().unwrap();
        let now = h.witnesses();
        if now.segment != original.segment && now.live != original.live {
            return Ok(());
        }
        if !more || now.segment != original.segment {
            break;
        }
    }
    Err("the first freeze past 8 MiB did not replace the log".into())
}

#[test]
fn the_first_freeze_past_the_ordinary_trigger_replaces_the_file() {
    ordinary_replacement(Defect::None).unwrap();
    let late = ordinary_replacement(Defect::ReplaceAtSixteen).unwrap_err();
    assert!(late.contains("first freeze past 8 MiB"), "{late}");
    println!("seed ReplaceAtSixteen: {late}");
}

/// Reach a late empty segment without an idle slice, then offer the largest batch
/// that leaves the engine its reserved light edit.
fn late_segment(
    defect: Defect,
    with_record: bool,
    replay_bytes: u64,
    preflight: bool,
) -> Result<(u64, u64), String> {
    use super::super::log::{EXTENT, REPLACE, WAIT};
    use crate::debt::{LIGHT_RECORD, MAX_RECORD};
    let dir = tempfile::tempdir().unwrap();
    let record_limit = if with_record && replay_bytes >= exact_store_api::MAX_BATCH_BYTES as u64 {
        replay_bytes.min(MAX_RECORD)
    } else {
        MAX_RECORD
    };
    let host = NativeDirectory::new(
        PARTITION,
        Options {
            replay_bytes,
            ..Options::default()
        },
    );
    let mut h = host.create(dir.path(), 11, 1).unwrap();
    let small = large_row(4, 50);
    let held = crate::debt::Request::measure(&small).record();
    let wanted = record_limit - LIGHT_RECORD - u64::from(with_record) * held;
    let overhead = crate::debt::Request::measure(&large_row(0, 0)).record();
    let largest = large_row(4, (wanted - overhead) as usize);
    let Disk::Two(volume) = h.disk.clone() else {
        unreachable!()
    };
    let end = || {
        let v = volume.borrow();
        v.log(v.live_file()).unwrap().physical
    };
    let fill = Options::default()
        .replay_bytes
        .min(REPLACE / 3 - exact_store_web::native::COPY_LIMIT as u64);
    for n in 1..=3 {
        h.commit(&large_row(n, fill as usize), Durability::Strict)
            .unwrap();
        while h.log_occupancy().0 != 0 {
            assert!(h.maintain().unwrap());
        }
    }
    if with_record {
        h.commit(&small, Durability::Strict).unwrap();
    }
    let old = h.witnesses().live;
    let start = end();
    assert!(start < REPLACE && start + wanted > WAIT, "start {start}");
    host.medium.borrow_mut().defect = defect;
    if preflight {
        let request = crate::debt::Request::measure(&largest);
        assert!(h.commit_held(request.bytes as usize, request.entries as usize));
    } else {
        assert_eq!(h.commit(&largest, Durability::Strict), Err(Refusal::Busy));
    }
    h.maintain().unwrap();
    if h.witnesses().live == old {
        return Err(format!(
            "wait at {start} for a {wanted} B record with no replacement owed"
        ));
    }
    assert_eq!(volume.borrow().engine_logs()[0] != 0, with_record);
    if with_record && wanted > replay_bytes {
        while h.log_occupancy().0 != 0 {
            assert!(h.maintain().unwrap());
        }
    }
    h.commit(&largest, Durability::Strict).unwrap();
    let extent = h.witnesses().extent;
    assert!(extent <= EXTENT, "log reached {extent} B");
    assert_eq!(
        h.get(&[1]).unwrap().unwrap(),
        vec![4; (wanted - overhead) as usize]
    );
    host.close(h).unwrap();
    drop(volume);
    let reopened = host.open(dir.path(), 1).unwrap();
    assert_eq!(reopened.get(&[1]).unwrap().unwrap()[0], 4);
    Ok((start, extent))
}

#[test]
fn the_largest_record_replaces_a_late_empty_segment() {
    let replay = Options::default().replay_bytes;
    let (start, extent) = late_segment(Defect::None, false, replay, false).unwrap();
    println!("empty segment at {start} B replaced in one slice; largest record fits in {extent} B");
    let refusal = late_segment(Defect::ExtentWithoutReplacement, false, replay, false).unwrap_err();
    assert!(refusal.contains("no replacement owed"), "{refusal}");
    println!("seed ExtentWithoutReplacement: {refusal}");
}

#[test]
fn a_record_waiting_below_the_ordinary_trigger_replaces_at_freeze() {
    for replay in [
        Options::default().replay_bytes,
        exact_store_api::MAX_BATCH_BYTES as u64,
    ] {
        for preflight in [false, true] {
            let (start, extent) = late_segment(Defect::None, true, replay, preflight).unwrap();
            println!("replay {replay}, preflight {preflight}: nonempty segment at {start} B froze and was replaced; retry fits in {extent} B");
        }
    }
    let replay = Options::default().replay_bytes;
    let refusal = late_segment(Defect::ExtentWithoutReplacement, true, replay, false).unwrap_err();
    assert!(refusal.contains("no replacement owed"), "{refusal}");
    println!("seed ExtentWithoutReplacement with a replay wait: {refusal}");
}

#[test]
fn the_largest_record_fits_or_owes_a_replacement_at_every_segment_start() {
    use super::super::log::{EXTENT, FLOOR_RESERVE, STEP, WAIT};
    use crate::debt::{LIGHT_RECORD, MAX_RECORD};
    let unit = UNIT as u64;
    let record = MAX_RECORD - LIGHT_RECORD;
    let ids = Ids::default();
    let engine = exact_store_web::native::Segment::empty(2, UNIT, 1, 1).unwrap();
    let data = exact_store_web::native::segment_data(2, &engine.logical).unwrap();
    let reservation = |frame, framed| {
        let mut group = Group::at(ids, frame);
        let (physical, prefix) = if framed {
            group.host(data.clone());
            (group.place(), 0)
        } else {
            (frame, 2 * unit)
        };
        physical + group.reservation(unit, physical, prefix, record as usize) + FLOOR_RESERVE
    };
    let fresh = reservation(unit, false);
    assert!(fresh <= WAIT, "replacement needs {fresh} B");
    let mut counted = [0; 2];
    for framed in [false, true] {
        let last = EXTENT - FLOOR_RESERVE - 2 * unit * u64::from(framed);
        for frame in (unit..=last).step_by(UNIT) {
            let need = reservation(frame, framed);
            let needs_replacement = need > WAIT;
            let admitted = if needs_replacement { fresh } else { need };
            assert!(admitted.next_multiple_of(STEP) <= EXTENT);
            counted[usize::from(needs_replacement)] += 1;
        }
    }
    assert!(counted.iter().all(|n| *n > 0));
    println!("largest {record} B record: {} starting shapes fit, {} replace, a fresh file needs {fresh} B", counted[0], counted[1]);
}

#[test]
#[ignore = "the idle replacement's publication and retirement cuts, hourly"]
fn idle_replacement_keeps_live_records_through_each_cut() {
    use super::readers_tests::judge_tests::{independent, synced, writer_leg, Scratch, Seed};
    let host = replacement_host();
    let dir = tempfile::tempdir().unwrap();
    let mut h = host.create(dir.path(), 11, 1).unwrap();
    // The idle replacement's own refusal and cuts, as recorded, without the log's fill.
    h.seed_fill(crate::FillSeed::Off);
    let replay = Options::default().replay_bytes;
    let row = large_row(1, ((2 * super::super::log::STEP + replay) / 2) as usize);
    h.commit(&row, Durability::Strict).unwrap();
    while h.log_occupancy().0 != 0 {
        assert!(h.maintain().unwrap());
    }
    h.commit(&large_row(2, 50), Durability::Strict).unwrap();
    h.commit(&large_row(3, 50), Durability::Relaxed).unwrap();
    let old = h.witnesses();

    let base = Tree::take(dir.path());
    let model = base.model();
    events(&h);
    host.medium.borrow_mut().free = Some(0);
    assert_eq!(h.maintain(), Err(Refusal::Full));
    assert_eq!(listing(dir.path()).0.len(), base.files.len());
    assert_eq!(Tree::take(dir.path()).image(), base.image());
    assert_eq!(h.get(&[1]).unwrap().unwrap(), vec![3; 50]);
    host.medium.borrow_mut().free = None;
    events(&h);
    assert_eq!(h.maintain(), Ok(false));
    let moves = events(&h);
    assert_eq!(h.witnesses().segment, old.segment);
    assert_ne!(h.witnesses().live, old.live);
    assert_eq!(h.get(&[1]).unwrap().unwrap(), vec![3; 50]);
    let mut model = model;
    let mut scratch = Scratch::new();
    let mut images = 0;
    for (operation, next) in moves
        .iter()
        .filter(|op| op.changes())
        .map(Some)
        .chain([None])
        .enumerate()
    {
        model.images(dir.path(), |image| {
            images += 1;
            let place = format!("idle replacement operation {operation}, image {images}");
            let (rows, commit) = independent(&image).unwrap_or_else(|e| panic!("{place}: {e}"));
            assert!((2..=3).contains(&commit), "{place}: commit {commit}");
            assert_eq!(rows, vec![(vec![1], vec![commit as u8; 50])], "{place}");
            assert!(
                synced(&image, Seed::None).is_ok_and(|v| (2..=commit).contains(&v.1)),
                "{place}"
            );
            let writer = writer_leg(&image, &replacement_host(), Seed::None, &mut scratch, false);
            assert_eq!(
                (writer.reading, writer.commit),
                (Ok(rows), Some(commit)),
                "{place}"
            );
        });
        if let Some(op) = next {
            model.step(op);
        }
    }
    assert!(images > 16);
    println!("{images} idle replacement cuts preserve the accepted live records");
}

fn small_store_at_rest(defect: Defect) -> Result<(u64, usize), String> {
    use super::super::log::STEP;
    let dir = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(
        PARTITION,
        Options {
            freeze_bytes: STEP / 16,
            ..Options::default()
        },
    );
    host.medium.borrow_mut().defect = defect;
    let mut h = host.create(dir.path(), 11, 1).unwrap();
    let mut most = 0;
    let mut replacements = 0;
    for session in 1..=40 {
        for batch in 0..3 {
            let edits = Batch::new(
                (0..100u8)
                    .map(|key| Operation::Put(vec![key], vec![session + batch; 3 * UNIT / 4])),
            )
            .unwrap();
            h.commit(&edits, Durability::Strict).unwrap();
        }
        let old = h.witnesses().live;
        while h.maintain().unwrap() {}
        let w = h.witnesses();
        replacements += usize::from(old != w.live);
        most = most.max(w.extent);
        // The live frames and their floor with the written room, rounded up by a step, and
        // 2 MiB of dead prefix (LLP 1172.026.004.002.003 §4).
        if w.extent > 3 * STEP + crate::native::fill::AHEAD {
            return Err(format!(
                "rest-size law: session {session} holds {} B of log",
                w.extent
            ));
        }
        host.close(h).unwrap();
        h = host.open(dir.path(), 1).unwrap();
        assert_eq!(
            h.get(&[0]).unwrap().unwrap(),
            vec![session + 2; 3 * UNIT / 4]
        );
    }
    Ok((most, replacements))
}

#[test]
fn a_small_store_replaces_its_dead_log_prefix_at_rest() {
    let (most, replacements) = small_store_at_rest(Defect::None).unwrap();
    assert!(replacements != 0);
    println!("100 rows, 120 batches in 40 sessions: largest rest extent {most} B, {replacements} replacements");
    let refusal = small_store_at_rest(Defect::IdleKeepsLog).unwrap_err();
    assert!(refusal.contains("rest-size law"), "{refusal}");
    println!("seed IdleKeepsLog: {refusal}");
}

/// A flush syncs its advancing segment start while the engine's relaxed group stays
/// logically open. The following strict commit may have an unaligned logical offset.
#[test]
fn a_root_barrier_preserves_the_engines_open_logical_group() {
    let host = layout_host();
    let dir = tempfile::tempdir().unwrap();
    let mut h = host.create(dir.path(), 11, 1).unwrap();
    while h.maintain().unwrap() {}
    let put = |n| Batch::new([Operation::Put(vec![n], vec![n; 50])]).unwrap();
    h.commit(&put(1), Durability::Relaxed).unwrap();
    let before = engine_live(&h);
    while engine_live(&h) == before {
        assert!(h.maintain().unwrap());
    }
    h.commit(&put(2), Durability::Relaxed).unwrap();
    // Complete the first flush, but stop before the next freeze.
    let root_before = h.witnesses().root;
    while h.witnesses().root == root_before {
        assert!(h.maintain().unwrap());
    }
    h.commit(&put(3), Durability::Strict).unwrap();
    drop(h);
    let image = Tree::take(dir.path()).image();
    let (selector, files) = super::super::cuts_tests::selected(&image).unwrap();
    let offline = read_native(PARTITION, &selector, &files);
    let Outcome::Store(s) = offline else {
        panic!("independent reader refused the logical continuation: {offline:?}");
    };
    let reopened = host.open(dir.path(), 1).unwrap();
    assert_eq!(all_rows(&reopened).unwrap(), s.rows);
    assert_eq!(s.last_commit, 3);
}

/// Operations on a manifest's name over a creation, freezes and flushes to rest, a close
/// and a clean open, a kill and the recovering open, and maintenance after it, under
/// `defect`: none, or the first kind of operation named.
fn manifest_operations(defect: Defect) -> Result<String, String> {
    let host = layout_host();
    host.medium.borrow_mut().defect = defect;
    let root = tempfile::tempdir().unwrap();
    NativeDirectory::take_work();
    let mut h = host.create(root.path(), 11, 1).unwrap();
    let row = |n: u8| Batch::new([Operation::Put(vec![n], vec![n; 50])]).unwrap();
    for n in 1..=6 {
        h.commit(&row(n), Durability::Strict).unwrap();
        let before = engine_live(&h);
        while h.maintain().unwrap() {}
        assert_ne!(
            engine_live(&h),
            before,
            "maintenance must exercise a freeze"
        );
    }
    host.close(h).unwrap();
    let mut h = host.open(root.path(), 1).unwrap();
    h.commit(&row(7), Durability::Strict).unwrap();
    h.commit(&row(8), Durability::Relaxed).unwrap();
    drop(h);
    let mut h = host.open(root.path(), 1).unwrap();
    while h.maintain().unwrap() {}
    let work = NativeDirectory::take_work();
    let m = work.by[3];
    let named = [
        ("opened", m.opens),
        ("read", m.reads),
        ("asked the length of", m.lengths),
        ("made", m.creates),
        ("unlinked", m.unlinks),
    ];
    if let Some((what, n)) = named.iter().find(|(_, n)| *n != 0) {
        return Err(format!("the store {what} a manifest's name {n} times"));
    }
    Ok(format!(
        "six freezes, {} logs and {} run files made, {} files unlinked, no manifest",
        work.by[4].creates,
        work.by[5].creates,
        work.by[4].unlinks + work.by[5].unlinks
    ))
}

#[test]
fn no_operation_names_a_manifest() {
    println!("{}", manifest_operations(Defect::None).unwrap());
    let seeded = manifest_operations(Defect::OpenReadsManifest).unwrap_err();
    assert!(
        seeded.starts_with("the store opened a manifest's name"),
        "{seeded}"
    );
    println!("seed OpenReadsManifest: {seeded}");
}

/// The latest manifest's engine log number.
fn engine_live(h: &Handle) -> u32 {
    let Disk::Two(volume) = &h.disk else {
        unreachable!()
    };
    volume
        .borrow()
        .manifests
        .iter()
        .filter_map(|b| manifest_files(b).ok())
        .max_by_key(|m| m.0)
        .unwrap()
        .2[1]
}

/// The file operations a handle's directory made since the last call.
fn events(h: &Handle) -> Vec<NativeOp> {
    let Disk::Two(v) = &h.disk else {
        unreachable!()
    };
    v.borrow().names.events.take()
}

/// The next file number of an image's selected root, above every file a root names.
fn next_of(image: &Image) -> Option<u32> {
    let (selector, files) = super::super::cuts_tests::selected(image)?;
    let s = read_selector(&selector).ok()?;
    Some(read_slots(files.get("0")?, s.store).ok()?.root.next)
}

/// From `image`, an open, a strict commit and maintenance to rest: the files it makes, or
/// the first below the selected root's next file number.
fn made_again(image: &Image, defect: Defect) -> Result<usize, String> {
    let Some(next) = next_of(image) else {
        return Ok(0);
    };
    let root = materialize(image);
    let host = layout_host();
    host.medium.borrow_mut().defect = defect;
    let mut h = host
        .open(root.path(), 1)
        .map_err(|e| format!("open refused: {e:?}"))?;
    let row = Batch::new([Operation::Put(vec![99], vec![9; 50])]).unwrap();
    h.commit(&row, Durability::Strict)
        .map_err(|e| format!("{e:?}"))?;
    while h.maintain().map_err(|e| format!("{e:?}"))? {}
    let mut made = 0;
    for op in events(&h) {
        let NativeOp::Create(_, path) = op else {
            continue;
        };
        let leaf = path.file_name().unwrap().to_string_lossy().into_owned();
        let Some(n) = leaf[1..].parse::<u32>().ok().filter(|_| own_name(&leaf)) else {
            continue;
        };
        made += 1;
        if n < next {
            return Err(format!(
                "made {leaf} below the selected root's next file number {next}"
            ));
        }
    }
    Ok(made)
}

/// Every image of every operation of a freeze, its flush, its spares and its retirement:
/// what the restarted store makes is numbered at or past the selected root's next file
/// number. Answers the images, those that hold a retired name an unlink left uncarried, and
/// the files made, or the first number made again.
fn freeze_cuts(defect: Defect) -> Result<String, String> {
    let host = replacement_host();
    let root = tempfile::tempdir().unwrap();
    let (mut h, _, tail) = before_replacement(&host, root.path());
    let base = super::super::cuts_tests::Base::take(root.path().to_owned());
    let file = h.witnesses().live;
    events(&h);
    h.commit(&tail, Durability::Strict).unwrap();
    while h.maintain().unwrap() {}
    let ops = events(&h);
    assert_ne!(
        h.witnesses().live,
        file,
        "the history crosses the replacement boundary"
    );
    let (mut images, mut made, mut m) = (0, 0, base.model());
    let mut returned = BTreeMap::<char, usize>::new();
    // Names unlinked that no directory sync has carried yet.
    let mut unlinked: Vec<String> = Vec::new();
    let mut each = |m: &NativeCut, unlinked: &[String]| {
        let mut error = None;
        m.images(root.path(), |image| {
            let back = unlinked
                .iter()
                .find(|n| image.keys().any(|k| k.ends_with(&**n)));
            if let Some(name) = back {
                *returned.entry(name.chars().nth(1).unwrap()).or_default() += 1;
            }
            if error.is_none() {
                images += 1;
                match made_again(&image, defect) {
                    Ok(n) => made += n,
                    Err(e) => error = Some(format!("{e}, on image {images}")),
                }
            }
        });
        error.map_or(Ok(()), Err)
    };
    for op in ops.iter().filter(|op| op.changes()) {
        each(&m, &unlinked)?;
        m.step(op);
        match op {
            NativeOp::Unlink(p) => {
                unlinked.push(format!("/{}", p.file_name().unwrap().to_string_lossy()))
            }
            NativeOp::Directory(_) => unlinked.clear(),
            _ => {}
        }
    }
    each(&m, &unlinked)?;
    if returned.len() < 2 {
        return Err(format!(
            "no image holds both a retired log's and a retired run file's name: {returned:?}"
        ));
    }
    Ok(format!(
        "{images} images, of them holding a retired name an unlink left uncarried {returned:?}; {made} files made after a restart"
    ))
}

#[test]
#[ignore = "every cut of a freeze, its flush and its spares, each image restarted, hourly"]
fn no_file_number_repeats_after_a_cut_at_any_operation_of_a_freeze() {
    println!("{}", freeze_cuts(Defect::None).unwrap());
    let seeded = freeze_cuts(Defect::NextFromListing).unwrap_err();
    assert!(
        seeded.contains("below the selected root's next file number"),
        "{seeded}"
    );
    println!("seed NextFromListing: {seeded}");
    let seeded = freeze_cuts(Defect::NextBelowRoot).unwrap_err();
    assert!(
        seeded.contains("below the selected root's next file number"),
        "{seeded}"
    );
    println!("seed NextBelowRoot: {seeded}");
}
