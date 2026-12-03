//! A store the writer opens takes its next commit. A freeze writes the new segment's frame
//! after the last barrier on the live log: after a relaxed commit the freeze's own barrier,
//! which covers the open group and its copy; after a strict commit the commit's. A slot root
//! naming the frozen segment and the new one, and its head, are synced before any barrier
//! covers that frame. Power lost there leaves the frame's place unwritten: the open reads the
//! live segment as empty, its frame owed at the chain's end, which is also where the frozen
//! group's floor would go.
use super::explore_tests::{all_rows, digest, materialize, reader, Rows, Tree, PARTITION};
use super::*;
use exact_store_api::{Batch, Durability, Operation, Store, StoreDirectory};
use exact_store_faults::NativeOp;
use exact_store_web::native::parts::Limits;

/// One public call of the history.
#[derive(Clone, Copy)]
enum Call {
    /// A commit, strict or relaxed, of puts of `(key, length)`; `None` deletes.
    Commit(bool, &'static [(u8, Option<usize>)]),
    /// `maintain` called until it owes no work, at most this many times.
    Maintain(usize),
    /// A close, then an open at the recorded epoch.
    CloseOpen,
    /// The handle dropped, then an open at the recorded epoch.
    DropOpen,
}
use Call::*;

/// Small slices, levels and parts, with fixed draws.
fn host() -> NativeDirectory {
    NativeDirectory::new(
        PARTITION,
        Options {
            slice_bytes: 4096,
            freeze_bytes: 1,
            level_bytes: 200,
            level_ratio: std::num::NonZeroU64::new(2).unwrap(),
            ..Options::default()
        },
    )
    .with_seal(UNIT as u64)
    .with_parts(
        Limits {
            cap: 2_560,
            floor: 530,
        },
        1,
    )
    .with_families(vec![vec![16], vec![32], vec![48]])
    .with_draws(51)
}

/// Strict commits, slices, a drop and a close each followed by an open, more strict commits
/// and slices; then a relaxed commit and the slices that freeze it: the last call.
/// [`STRICT_LAST`] makes that commit strict.
const HISTORY: [Call; 15] = [
    Commit(
        true,
        &[
            (7, Some(426)),
            (10, Some(169)),
            (27, Some(3300)),
            (52, Some(5405)),
        ],
    ),
    Maintain(4),
    Commit(true, &[(24, None)]),
    Commit(false, &[(1, Some(6413)), (32, Some(14667))]),
    Commit(true, &[(42, Some(153)), (52, Some(6))]),
    Maintain(3),
    Maintain(5),
    DropOpen,
    CloseOpen,
    Commit(true, &[(1, Some(274)), (17, Some(8)), (18, Some(276))]),
    Commit(
        true,
        &[
            (19, Some(16)),
            (20, Some(20393)),
            (41, Some(48)),
            (63, Some(353)),
        ],
    ),
    Maintain(7),
    Maintain(6),
    Commit(false, &[(32, Some(1))]),
    Maintain(5),
];

/// The history's last commit, made strict: the freeze after it closes no open group, so it
/// makes no barrier of its own and its frame follows the commit's barrier.
const STRICT_LAST: usize = 13;

fn batch(entries: &[(u8, Option<usize>)]) -> Batch {
    Batch::new(entries.iter().map(|&(k, len)| match len {
        Some(n) => Operation::Put(vec![k], vec![k; n]),
        None => Operation::Delete(vec![k]),
    }))
    .unwrap()
}

/// Runs `history` from creation; answers its directory, the empty tree before creation and
/// every event since.
fn run(history: &[Call]) -> (tempfile::TempDir, Tree, Vec<NativeOp>) {
    let root = tempfile::tempdir().unwrap();
    let host = host();
    let base = Tree::take(root.path());
    let mut h = host.create(root.path(), 11, 1).unwrap();
    let mut epoch = 1;
    for &call in history {
        match call {
            Commit(strict, entries) => {
                let mode = match strict {
                    true => Durability::Strict,
                    false => Durability::Relaxed,
                };
                h.commit(&batch(entries), mode).unwrap();
            }
            Maintain(n) => {
                for _ in 0..n {
                    if !h.maintain().unwrap() {
                        break;
                    }
                }
            }
            CloseOpen | DropOpen => {
                if matches!(call, CloseOpen) {
                    host.close(h).unwrap();
                } else {
                    drop(h);
                }
                h = match host.open(root.path(), epoch) {
                    Err(Refusal::Superseded { recorded, .. }) => {
                        epoch = recorded;
                        host.open(root.path(), recorded).unwrap()
                    }
                    other => other.unwrap(),
                };
            }
        }
    }
    let events = std::mem::take(&mut *host.events.borrow_mut());
    drop(h);
    (root, base, events)
}

/// The rows `before` with the puts of each of `batches` applied in turn.
fn applied(before: &Rows, batches: &[&[(u8, Option<usize>)]]) -> Rows {
    let mut rows: std::collections::BTreeMap<Vec<u8>, Vec<u8>> = before.iter().cloned().collect();
    for entries in batches {
        for &(k, len) in entries.iter() {
            match len {
                Some(n) => rows.insert(vec![k], vec![k; n]),
                None => rows.remove(&vec![k]),
            };
        }
    }
    rows.into_iter().collect()
}

/// Whether the store in `dir` loads with its root's live segment unframed at the chain's end,
/// its frame owed at `frame`: what the open reads before it settles, with nothing written.
fn owes_frame_at(host: &NativeDirectory, dir: &Path, frame: u64) -> bool {
    let lease = host.lock(dir).unwrap();
    let s = host.selected(dir).unwrap();
    let Ok(v) = Volume::load(active_path(dir, s), s, lease, host.names(), None) else {
        return false;
    };
    v.live_seg().is_some_and(|s| !s.framed && s.frame == frame)
}

/// Runs `history` and loses power after the freeze's slot root and its head are synced,
/// before any barrier covers the new segment's frame. Every store left is read by the
/// independent reader and opened as an app starts, with the same rows; it takes a relaxed
/// and a strict commit and reads both, closes, opens again with the same rows, and the reader
/// finds them in what it left. Answers how many stores were judged and how many owed their
/// live segment's frame at the chain's end.
fn judge(history: &[Call]) -> (usize, usize) {
    let (root, base, events) = run(history);
    let names: std::collections::BTreeMap<u64, String> = events
        .iter()
        .filter_map(|e| match e {
            NativeOp::Create(id, p) => Some((*id, p.file_name()?.to_string_lossy().into())),
            _ => None,
        })
        .collect();
    let named = |id: &u64, first: char| names.get(id).is_some_and(|n| n.starts_with(first));
    let slots = |id: &u64| names.get(id).is_some_and(|n| n == "0");
    // The first write to a log file after the last barrier on one; it must be the freeze's
    // segment frame: a group frame whose logical offset, bytes 48 to 56, is all ones, and its
    // copy, whose header is the frame's.
    let (frame, at) = events
        .iter()
        .rposition(|e| matches!(e, NativeOp::Sync(id) if named(id, 'l')))
        .and_then(|s| {
            (s + 1..events.len()).find_map(|i| match &events[i] {
                NativeOp::Write(id, at, b) if named(id, 'l') => Some((i, (*at, b))),
                _ => None,
            })
        })
        .expect("a log write after the last log barrier");
    let (at, bytes) = at;
    assert!(
        bytes.len() == 2 * UNIT
            && &bytes[..8] == b"ExGroup2"
            && bytes[48..56] == [0xff; 8]
            && bytes[..56] == bytes[UNIT..UNIT + 56],
        "the first log write after the last log barrier, at {at}, is not a segment frame \
         beginning a group with its copy: {:?}",
        (bytes.len(), &bytes[..56], bytes.get(UNIT..UNIT + 56))
    );
    // The slot root's sync and the head's after it.
    let stop = (frame..events.len())
        .filter(|&i| matches!(&events[i], NativeOp::Sync(id) if slots(id)))
        .nth(1)
        .expect("a root and its head synced after the frame")
        + 1;
    let mut m = base.model();
    for e in &events[..stop] {
        m.step(e);
    }
    let relaxed: &[(u8, Option<usize>)] = &[(5, Some(218)), (30, Some(18_132))];
    let strict: &[(u8, Option<usize>)] = &[(6, Some(100))];
    let mut seen = std::collections::BTreeSet::new();
    let mut owed = 0;
    let mut bad = Vec::new();
    m.images(root.path(), |image| {
        if !seen.insert(digest(&image)) {
            return;
        }
        let what = format!("store {}", seen.len());
        let read = match reader(&image) {
            Ok((rows, _)) => rows,
            Err(e) => return bad.push(format!("{what}: the reader refused {e}")),
        };
        let dir = materialize(&image);
        let host = host();
        owed += usize::from(owes_frame_at(&host, dir.path(), at as u64));
        let mut h = match host.open_next(dir.path()) {
            Ok((h, _)) => h,
            Err(e) => return bad.push(format!("{what}: open refused {e:?}")),
        };
        let before = all_rows(&h).unwrap();
        if before != read {
            return bad.push(format!(
                "{what}: the writer reads {} rows, the reader {}",
                before.len(),
                read.len()
            ));
        }
        if let Err(e) = h.commit(&batch(relaxed), Durability::Relaxed) {
            return bad.push(format!("{what}: relaxed commit refused {e:?}"));
        }
        if let Err(e) = h.commit(&batch(strict), Durability::Strict) {
            return bad.push(format!("{what}: strict commit refused {e:?}"));
        }
        let after = applied(&before, &[relaxed, strict]);
        if all_rows(&h).as_ref() != Ok(&after) {
            return bad.push(format!("{what}: the commits' rows not read back"));
        }
        if let Err(e) = host.close(h) {
            return bad.push(format!("{what}: close refused {e:?}"));
        }
        match host.open_next(dir.path()) {
            Ok((h, _)) if all_rows(&h).as_ref() == Ok(&after) => {}
            Ok(_) => return bad.push(format!("{what}: the second open reads other rows")),
            Err(e) => return bad.push(format!("{what}: second open refused {e:?}")),
        }
        match reader(&Tree::take(dir.path()).image()) {
            Ok((rows, _)) if rows == after => {}
            other => bad.push(format!("{what}: the reader after the close: {other:?}")),
        }
    });
    assert!(
        bad.is_empty(),
        "{} of {} stores; first: {:?}",
        bad.len(),
        seen.len(),
        &bad[..bad.len().min(2)]
    );
    (seen.len(), owed)
}

/// After a relaxed commit, the freeze's barrier covers the open group and its copy; power
/// is lost before any barrier covers the frame that follows it.
#[test]
fn a_store_whose_freeze_frame_did_not_land_takes_its_next_commit() {
    let (stores, owed) = judge(&HISTORY);
    println!("{stores} stores, {owed} owing the live frame");
    assert!(
        owed > 0,
        "no store of {stores} owes the live segment's frame"
    );
}

/// After a strict commit, the freeze closes no open group and makes no barrier: the frame
/// follows the commit's barrier, and the root that names it is synced before any barrier
/// covers it. The open resumes at no copied group whose floor's place is the frame's own.
#[test]
fn a_store_whose_frame_after_a_strict_commit_did_not_land_takes_its_next_commit() {
    let mut history = HISTORY;
    let Commit(false, entries) = history[STRICT_LAST] else {
        unreachable!()
    };
    history[STRICT_LAST] = Commit(true, entries);
    let (stores, owed) = judge(&history);
    println!("{stores} stores, {owed} owing the live frame");
    assert!(
        owed > 0,
        "no store of {stores} owes the live segment's frame"
    );
}
