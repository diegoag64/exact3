//! The slice law at the longest keys (LLP 1172.026.004 §5). Under keys of 1,024 bytes
//! and values of at most 8, a block holds three entries, a leaf page of the index names
//! three blocks and a page above names three pages, so the index is deep and its pages
//! are a large share of what a job reads. The policy's own jobs run: flushes of rounds
//! of equal length whose keys interleave, the joins of three runs of the newest level,
//! and the merges of two runs of the next level. Each maintenance call that is no
//! freeze is held to the slice in bytes written, one write and one flush, and its file
//! calls are counted against 3 × floor(B / 4,092) + 11, with a page for each level
//! below each input's root and its first block more in the slice that first reads the
//! inputs.
//!
//! The count is over that figure where the index is deep. A cursor that steps from the
//! last block under one entry of its root to the first under the next reads a page of
//! each level below the root, and runs of one shape step so in the same call: a join
//! of three runs six levels deep makes 23 file calls in a slice of 4,092 bytes, where
//! the figure is 14. What holds at every depth is the figure and a page more for each
//! level below the root of each input, which is what the check asserts; the calls over
//! the figure alone are counted beside it.
use super::*;

const KEY: usize = exact_store_api::MAX_KEY_BYTES;
const ROUNDS: u32 = 10;
const WRITES: &str = "a maintenance call at the longest keys made more than one write";
const BYTES: &str = "a maintenance call at the longest keys wrote past its slice";
const FLUSHES: &str = "a maintenance call at the longest keys flushed more than once";
const CALLS: &str = "a maintenance call at the longest keys made more file calls than its law";

/// The key of `row`, which differs from its neighbours' in its last bytes or its first.
fn long(row: u32, last: bool) -> Vec<u8> {
    let mut key = vec![7; KEY];
    let at = if last { KEY - 4 } else { 0 };
    key[at..at + 4].copy_from_slice(&row.to_be_bytes());
    key
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Flush,
    Join,
    Down,
}

/// What the calls of one history cost.
#[derive(Debug, Default)]
struct Found {
    /// The jobs begun of each kind, and the deepest index among their inputs.
    jobs: [u32; 3],
    depth: usize,
    /// The calls that were no freeze, and the law's file calls for one.
    calls: u64,
    law: u64,
    /// The most file calls of a call of each kind behind its job's first slice, and the
    /// most of a first slice beyond its inputs' descents.
    peak: [u64; 3],
    first: u64,
    /// The calls over the law's figure, and the one furthest over: its file calls, its
    /// kind, its inputs and the depth of the deepest.
    over: u64,
    worst: Option<(u64, Kind, usize, usize)>,
    /// The first call refused: by its writes, its bytes or its flushes, or by its file
    /// calls over the figure and a page for each level below each input's root.
    refused: Option<&'static str>,
}

/// Ten rounds of `each` rows in slices of `slice` bytes, with a rest behind each. A
/// freeze is owed by a round's last row, and the newest level ends at four rounds'
/// entries: three flushes are joined into a run that, with its index, is of the next
/// level, and each such run after the first is merged with the run below it.
fn history(each: u32, slice: usize, last: bool, defect: Defect) -> Found {
    let options = Options {
        slice_bytes: slice,
        freeze_bytes: u64::MAX,
        freeze_entries: u64::from(each) - 1,
        freeze_extent: u64::MAX,
        level_bytes: 4 * u64::from(each) * (KEY as u64 + 16),
        ..Options::default()
    };
    let volume = Volume::new();
    let mut directory = WebDirectory::with_options(volume.clone(), options).unwrap();
    directory.defect = defect;
    let mut store = directory.open(Path::new(DIR), 1).unwrap();
    let mut found = Found {
        law: 3 * (slice as u64 / (format::UNIT - 4)) + 11,
        ..Found::default()
    };
    let mut seen: (FileNumber, Option<FileNumber>) = (store.live(), None);
    for round in 0..ROUNDS {
        let rows: Vec<u32> = (0..each).map(|row| row * ROUNDS + round).collect();
        for rows in rows.chunks(64) {
            let put =
                |&row: &u32| Operation::Put(long(row, last), vec![round as u8; row as usize % 9]);
            let batch = Batch::new(rows.iter().map(put)).unwrap();
            store.commit(&batch, Durability::Relaxed).unwrap();
        }
        store.commit(&Batch::default(), Durability::Strict).unwrap();
        loop {
            volume.serve(&store);
            // The job whose slice this call is, where it is one: the flush goes first.
            let job = [&store.rewrite, &store.merge]
                .into_iter()
                .flatten()
                .next()
                .filter(|_| store.retired.is_none())
                .map(|job| (job.job, job.offset == 0));
            let frozen = store.state.frozen;
            let before = volume.counts.get();
            let more = store.maintain().unwrap();
            let after = volume.counts.get();
            found.jobs[Kind::Flush as usize] += u32::from(store.live() != seen.0);
            let merge = store.merge.as_ref().map(|merge| merge.file);
            if let Some(job) = store.merge.as_ref().filter(|_| merge != seen.1) {
                let inputs = &store.runs[job.job.from..job.job.to];
                let join = inputs.iter().all(|run| store.level(run) == 0);
                found.jobs[if join { Kind::Join } else { Kind::Down } as usize] += 1;
            }
            seen = (store.live(), merge);
            let freeze = store.state.frozen != frozen && store.state.frozen.is_some();
            if !freeze {
                let calls = after.total() - before.total();
                found.calls += 1;
                let checks = [
                    (after.writes - before.writes > 1, WRITES),
                    (
                        after.written_bytes - before.written_bytes > slice as u64,
                        BYTES,
                    ),
                    (after.flushes - before.flushes > 1, FLUSHES),
                ];
                for (wrong, refusal) in checks {
                    if wrong {
                        found.refused.get_or_insert(refusal);
                    }
                }
                // The inputs are read as the list had them before the call, which
                // publishes nothing in a call that takes a slice.
                let sliced = job.filter(|_| store.runs.len() >= job.map_or(0, |(job, _)| job.to));
                let (kind, inputs, depth, descents, pages) = match sliced {
                    Some((job, first)) => {
                        let inputs = &store.runs[job.from..job.to];
                        let join = inputs.iter().all(|run| store.level(run) == 0);
                        let kind = match (job.frozen, join) {
                            (true, _) => Kind::Flush,
                            (false, true) => Kind::Join,
                            (false, false) => Kind::Down,
                        };
                        let depth = inputs.iter().map(|run| run.depth()).max().unwrap_or(0);
                        let descents: usize = inputs.iter().map(|run| run.depth()).sum();
                        found.depth = found.depth.max(depth);
                        let pages = (descents - inputs.len()) as u64;
                        let descents = [0, descents as u64][usize::from(first)];
                        (kind, inputs.len(), depth, descents, pages)
                    }
                    None => (Kind::Flush, 0, 0, 0, 0),
                };
                if descents > 0 {
                    found.first = found.first.max(calls.saturating_sub(descents));
                } else {
                    let peak = &mut found.peak[kind as usize];
                    *peak = (*peak).max(calls);
                }
                if calls > found.law + descents.max(pages) {
                    found.refused.get_or_insert(CALLS);
                }
                if calls > found.law + descents {
                    found.over += 1;
                    let excess = calls - found.law - descents;
                    if found.worst.is_none_or(|worst| excess > worst.0 - found.law) {
                        found.worst = Some((calls - descents, kind, inputs, depth));
                    }
                }
            }
            if !more {
                break;
            }
        }
        volume.serve(&store);
    }
    // Every row is read back, the last round's bytes under the last round's keys.
    let mut rows = 0;
    store.range(ALL, &mut |_, _| (rows += 1, true).1).unwrap();
    assert_eq!(rows, each * ROUNDS);
    let key = long((each - 1) * ROUNDS + ROUNDS - 1, last);
    let value = vec![ROUNDS as u8 - 1; ((each - 1) * ROUNDS + ROUNDS - 1) as usize % 9];
    assert_eq!(store.get(&key), Ok(Some(value)));
    println!(
        "{each} rows a round, slices of {slice} B, keys that differ {}, {defect:?}: \
         {found:?}",
        ["first", "last"][usize::from(last)]
    );
    found
}

/// The figure and a page for each level below each input's root hold in slices of
/// 8 KiB, through three joins and two merges between levels, at 81 rows a round, whose
/// runs are three to five levels deep. There no call is over the figure alone.
#[test]
fn the_slice_law_holds_at_the_longest_keys() {
    let found = history(81, 8 << 10, true, Defect::None);
    assert_eq!((found.refused, found.over), (None, 0), "{found:?}");
    assert!(found.jobs == [ROUNDS, 3, 2] && found.depth == 5 && found.first <= found.law);
}

/// The same under keys that differ in their first bytes, at the least slice and at
/// 1,024 bytes, which take a key each; then at 729 and 2,187 rows a round, seven and
/// eight levels deep, at the least slice, at one block, at 8 KiB and at the default
/// 32 KiB. The calls over the figure alone are counted: none at 81 rows a round or at
/// 32 KiB, and some at each slice under that where the index is seven levels deep or
/// more. The seeds: a slice of four times its budget writes past it, a writer that
/// writes a block a call makes more than one write, and a reader that takes each index
/// page twice makes more file calls than the figure and the pages below its inputs'
/// roots.
#[test]
#[ignore = "hourly: the slice law at the longest keys at 729 and 2,187 rows a round"]
fn hourly_the_slice_law_holds_at_the_longest_keys() {
    for (slice, last) in [(manifest::MAX_BYTES, true), (1_024, true), (8 << 10, false)] {
        let found = history(81, slice, last, Defect::None);
        assert_eq!((found.refused, found.over), (None, 0), "{found:?}");
    }
    let mut over = Vec::new();
    for each in [729, 2_187] {
        for slice in [manifest::MAX_BYTES, 4_092, 8 << 10, 32 << 10] {
            let found = history(each, slice, each == 729, Defect::None);
            assert_eq!(found.refused, None, "{found:?}");
            assert!(found.jobs == [ROUNDS, 3, 2] && found.depth >= 7);
            over.push(found.over);
        }
    }
    println!("calls over 3 x floor(B / 4,092) + 11 alone: {over:?}");
    assert_eq!((over[3], over[7]), (0, 0), "{over:?}");
    for (defect, slice, refusal) in [
        (Defect::OversizeSlice, 8 << 10, BYTES),
        (Defect::WritesByBlock, 8 << 10, WRITES),
        (Defect::PageTwice, 1_024, CALLS),
    ] {
        let found = history(81, slice, true, defect);
        assert_eq!(found.refused, Some(refusal), "{defect:?}: {found:?}");
    }
}
