//! The space mark (LLP 1172.026.004 §3): after 30,000 single edits, bytes on disk are
//! within 1.5 times live bytes once maintenance owes nothing. Read over the store behind
//! the pool, with the worker's loop as `pace` models it: a fill, the rest of a store left
//! alone, the edits sent back to back with the worker's own calls behind each, and the
//! rest again. Nothing forces a merge.
//!
//! Bytes on disk are the lengths of the origin's fourteen fixed names: the two slots and
//! the pool's files, each with the unit at its head. Live bytes are the keys and values
//! a range over the whole store returns.
use super::pace::Session;
use crate::debt::Seed;
use crate::pool::UNIT;
use exact_store_api::{Batch, Bound, Durability, Operation, Range, Store};
use exact_store_web::Options;

/// A row is a 300-byte value under a 40-byte key, with an entry in an index that follows
/// the rows' order, as a thread's time does, and an entry in one that scatters; an index
/// entry is a 40-byte key with no value. An edit's outbox change is the row's key under
/// a 16-byte key that rises.
fn row(row: u64) -> Vec<u8> {
    format!("r{row:039}").into_bytes()
}

fn scattered(row: u64, version: u32) -> Vec<u8> {
    let hash = (row << 20 | u64::from(version)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    format!("s{hash:020}{row:019}").into_bytes()
}

/// The edit a mark's reading commits: the row put again with an outbox change that
/// stays, the same with the row's scattered entry moved, or the harness's edit.
#[derive(Clone, Copy, PartialEq)]
enum Edit {
    Stands,
    Moves,
    Harness,
}

/// The harness's keys, each a tuple as fixed-width text: the row `m(thread, time, id)`,
/// 40 bytes under 300; its lookup entry `k(id)`, 16 bytes under the row's key; the index
/// entries `a(bucket, thread, time, id)`, `b` and `c`, 40 bytes and no value; the source
/// entry `s("trial")`; and the outbox entry `o(sequence)`, 16 bytes under the row's key.
fn harness(at: u64, version: u32) -> Vec<Operation> {
    let key = format!("m{:08}{at:016}{at:015}", at / 100).into_bytes();
    let index = |name: char| {
        let hash = (at << 8 | name as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        Operation::Put(format!("{name}{hash:020}{at:019}").into_bytes(), Vec::new())
    };
    vec![
        Operation::Put(key.clone(), vec![at as u8; 300]),
        Operation::Put(format!("k{at:015}").into_bytes(), key),
        Operation::Put(bucket(at, version), Vec::new()),
        index('b'),
        index('c'),
    ]
}

fn bucket(at: u64, version: u32) -> Vec<u8> {
    let bucket = (at + u64::from(version)) % 10;
    format!("a{bucket}{:07}{at:016}{at:015}", at / 100).into_bytes()
}

/// The source entry and the outbox entry of a sequence: 14 and 56 bytes.
fn queued(sequence: u64) -> [Operation; 2] {
    let outbox = format!("o{sequence:015}").into_bytes();
    [
        Operation::Put(b"strial".to_vec(), sequence.to_be_bytes().to_vec()),
        Operation::Put(outbox, vec![7; 40]),
    ]
}

/// A strict batch of 100 new rows in order, each with its index entries.
fn filled(from: u64, edit: Edit) -> Batch {
    let entries = |at: u64| {
        if edit == Edit::Harness {
            return harness(at, 0);
        }
        vec![
            Operation::Put(row(at), vec![at as u8; 300]),
            Operation::Put(format!("t{at:039}").into_bytes(), Vec::new()),
            Operation::Put(scattered(at, 0), Vec::new()),
        ]
    };
    Batch::new((from..from + 100).flat_map(entries)).unwrap()
}

/// One strict commit that edits one row: the row put again, its entry in the scattering
/// index moved, which is a delete and a put, and an outbox change. Its entry in the
/// ordered index stands. The harness's edit is seven puts and two deletes: the row, its
/// lookup entry and its three index entries, of which one moves to the next bucket so
/// that its old key is deleted, the source entry, and the outbox entry of this sequence
/// with the delete of the one before it. Its outbox is a queue.
fn edited(at: u64, version: u32, edit: u64, kind: Edit, rows: u64) -> Batch {
    if kind == Edit::Harness {
        let puts = harness(at, version + 1)
            .into_iter()
            .chain(queued(rows + edit));
        let before = format!("o{:015}", rows + edit - 1).into_bytes();
        let deletes = [bucket(at, version), before].map(Operation::Delete);
        return Batch::new(puts.chain(deletes)).unwrap();
    }
    let moves = kind == Edit::Moves;
    let moved = [
        Operation::Delete(scattered(at, version)),
        Operation::Put(scattered(at, version + 1), Vec::new()),
    ];
    let kept = [
        Operation::Put(row(at), vec![edit as u8; 300]),
        Operation::Put(format!("o{edit:015}").into_bytes(), row(at)),
    ];
    Batch::new(kept.into_iter().chain(moved.into_iter().filter(|_| moves))).unwrap()
}

/// What the origin holds, in bytes, and the rows a reader is returned.
#[derive(Debug, Default)]
struct Reading {
    /// Every key and value a range over the whole store returns, and how many rows.
    live: u64,
    rows: u64,
    /// The lengths of the fourteen fixed names, which is all of the parts below.
    disk: u64,
    /// The two slots.
    slots: u64,
    /// The unit at the head of each pool file that holds a numbered file.
    units: u64,
    /// The runs the manifest lists, newest first, each as its length.
    runs: Vec<u64>,
    /// The logs the manifest lists, each as its extent.
    logs: Vec<u64>,
    /// Numbered files the manifest does not list.
    other: u64,
    /// What maintenance has written since the store was opened.
    written: u64,
}

impl Reading {
    /// Bytes on disk over live bytes, in thousandths.
    fn ratio(&self) -> u64 {
        self.disk * 1000 / self.live
    }

    fn line(&self, when: &str) -> String {
        format!(
            "{when}: {} rows, {} B live, {} B on disk, ratio {}.{:03}: runs {:?}, logs {:?}, \
             units {}, slots {}, unlisted {}; maintenance has written {} B",
            self.rows,
            self.live,
            self.disk,
            self.ratio() / 1000,
            self.ratio() % 1000,
            self.runs,
            self.logs,
            self.units,
            self.slots,
            self.other,
            self.written
        )
    }
}

fn read(store: &Session) -> Reading {
    let mut reading = Reading {
        written: store.store.written().maintained,
        ..Reading::default()
    };
    let all = Range {
        lo: Bound::Unbounded,
        hi: Bound::Unbounded,
        limit: usize::MAX,
        reverse: false,
    };
    let mut count = |key: &[u8], value: &[u8]| {
        reading.live += (key.len() + value.len()) as u64;
        reading.rows += 1;
        true
    };
    store.store.range(all, &mut count).unwrap();
    let names = store.names();
    reading.disk = names.iter().map(|name| name.0).sum();
    reading.slots = names[0].0 + names[1].0;
    // The manifest is the slot of the higher generation. It lists each run as its number
    // and length, and then the logs.
    let word = |slot: &[u8], at: usize| u32::from_le_bytes(slot[at..at + 4].try_into().unwrap());
    let generation = |slot: &[u8]| u64::from_le_bytes(slot[16..24].try_into().unwrap());
    let slot = names[..2].iter().max_by_key(|name| generation(&name.1));
    let slot = &slot.unwrap().1;
    let runs = word(slot, 36) as usize;
    let listed: Vec<u32> = (0..runs).map(|run| word(slot, 40 + 16 * run)).collect();
    let logs = 40 + 16 * runs;
    let logged: Vec<u32> = (0..word(slot, logs) as usize)
        .map(|log| word(slot, logs + 4 + 4 * log))
        .collect();
    // A pool file that holds a numbered file begins with a unit that states the number.
    let held: Vec<(u32, u64)> = names[2..]
        .iter()
        .filter(|name| name.0 > 0)
        .map(|name| (word(&name.1, 12), name.0 - UNIT as u64))
        .collect();
    reading.units = (held.len() * UNIT) as u64;
    let length = |number: &u32| held.iter().find(|file| file.0 == *number).unwrap().1;
    reading.runs = listed.iter().map(length).collect();
    reading.logs = logged.iter().map(length).collect();
    let unlisted = |file: &&(u32, u64)| !listed.contains(&file.0) && !logged.contains(&file.0);
    reading.other = held.iter().filter(unlisted).map(|file| file.1).sum();
    let parts = reading.slots + reading.units + reading.other;
    let files = reading.runs.iter().chain(&reading.logs).sum::<u64>();
    assert_eq!(reading.disk, parts + files, "{reading:?}");
    reading
}

/// The rest of a store left alone, as the worker takes it, until a call owes nothing.
fn rest(store: &mut Session) {
    store.rested();
    assert_eq!(store.maintain(), Ok(false), "the rest left work owed");
}

/// Fills `rows` rows, rests, sends `edits` single edits back to back and rests. Returns
/// the reading after the fill and after the edits.
fn mark(rows: u64, edits: u64, options: Options, kind: Edit) -> [Reading; 2] {
    let mut store = Session::open(Seed::Sound, options);
    for from in (0..rows).step_by(100) {
        store
            .commit(&filled(from, kind), Durability::Strict)
            .unwrap();
        store.own();
    }
    // A harness's row is five entries of 516 bytes, and its queue holds one entry.
    let harness = kind == Edit::Harness;
    if harness {
        let last = Batch::new(queued(rows - 1)).unwrap();
        store.commit(&last, Durability::Strict).unwrap();
        store.own();
    }
    rest(&mut store);
    let fill = read(&store);
    let held = [(3 * rows, 420 * rows), (5 * rows + 2, 516 * rows + 70)][usize::from(harness)];
    assert_eq!((fill.rows, fill.live), held);
    // The row an edit takes is where the golden ratio's multiples fall among the rows,
    // so the edits scatter over the keys and some rows are edited more than once.
    let mut versions = vec![0u32; rows as usize];
    for edit in 0..edits {
        let at = ((edit.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32) * rows) >> 32;
        let version = &mut versions[at as usize];
        let batch = edited(at, *version, edit, kind, rows);
        store.commit(&batch, Durability::Strict).unwrap();
        *version += 1;
        store.own();
    }
    rest(&mut store);
    let edited = read(&store);
    let held = [(3 * rows + edits, 420 * rows + 56 * edits), held][usize::from(harness)];
    assert_eq!((edited.rows, edited.live), held);
    [fill, edited]
}

/// The mark, after the fill and after the edits: at rest the origin holds at most 1.5
/// times the live bytes.
fn law(rows: u64, edits: u64, options: Options, kind: Edit) -> Result<[Reading; 2], String> {
    let readings = mark(rows, edits, options, kind);
    let when = [
        format!("after a fill of {rows} rows"),
        format!("after {edits} single edits"),
    ];
    for (reading, when) in readings.iter().zip(&when) {
        let line = reading.line(when);
        println!("{line}");
        if reading.disk * 2 > reading.live * 3 {
            return Err(format!("over 1.5 times live bytes {line}"));
        }
    }
    Ok(readings)
}

/// The marks' store of 64,000 rows and 30,000 edits at an eighth: every size the levels
/// and a freeze are set by is an eighth of its default, so the fill's run is above the
/// newest level and a run of edits above it reaches its level as it does at the mark.
const SMALL: (u64, u64) = (8_000, 3_750);

fn eighth() -> Options {
    Options {
        level_bytes: 1 << 20,
        level_deletes: 256,
        freeze_bytes: 128 << 10,
        freeze_entries: 1_024,
        freeze_extent: 512 << 10,
        ..Options::default()
    }
}

#[test]
fn bytes_on_disk_are_within_the_space_mark_after_single_edits() {
    let (rows, edits) = SMALL;
    let [fill, moved] = law(rows, edits, eighth(), Edit::Moves).unwrap();
    let [_, kept] = law(rows, edits, eighth(), Edit::Stands).unwrap();
    moves_write_what_edits_do(&fill, &moved, &kept).unwrap();
    let harness = law(rows, edits, eighth(), Edit::Harness).unwrap();
    queue_writes_what_edits_do(&harness, [&fill, &kept], edits).unwrap();
    // The edits' run waits for its level, with the deletes of the entries it moved or
    // with none: a run of edits is left above the fill's.
    assert_eq!((fill.runs.len(), moved.runs.len()), (1, 2));
    assert_eq!(kept.runs.len(), 2, "a run of edits above the fill's");
}

/// The write law of single edits, on the pool: edits that each move a scattered index
/// entry make maintenance write at most half as much again as edits that move none. The
/// moved entries' deletes lie apart, so they owe a merge down only by their count.
fn moves_write_what_edits_do(
    fill: &Reading,
    moved: &Reading,
    kept: &Reading,
) -> Result<(), String> {
    let [moved, kept] = [moved, kept].map(|reading| reading.written - fill.written);
    println!("maintenance wrote {moved} B for edits that move an entry and {kept} B for edits that move none");
    if moved * 2 > kept * 3 {
        return Err(format!("{moved} B is over 1.5 times {kept} B"));
    }
    Ok(())
}

/// The same law on the harness's edit, whose outbox is a queue: for a byte committed,
/// maintenance writes at most half as much again as for edits that move no entry and
/// leave their outbox entries. The queue's deletes lie one after another and no older
/// run holds their keys, so they are not written and owe no merge down. An edit commits
/// 642 bytes of keys and values there and 396 here.
fn queue_writes_what_edits_do(
    harness: &[Reading; 2],
    [fill, kept]: [&Reading; 2],
    edits: u64,
) -> Result<(), String> {
    let queue = harness[1].written - harness[0].written;
    let kept = kept.written - fill.written;
    let (queue, kept) = (
        queue as f64 / (642 * edits) as f64,
        kept as f64 / (396 * edits) as f64,
    );
    println!("maintenance wrote {queue:.1} B for a byte of the harness's edits and {kept:.1} B for a byte of edits that move no entry");
    if queue * 2.0 > kept * 3.0 {
        return Err(format!("{queue:.1} B is over 1.5 times {kept:.1} B"));
    }
    Ok(())
}

/// A store whose rest leaves superseded versions in a newer run for ever: its newest
/// level is one the edits never leave, and no count of deletes owes a merge down. Its
/// rest owes nothing and it holds every version the edits replaced.
#[test]
fn seeded_store_that_keeps_superseded_versions_at_rest_is_over_the_space_mark() {
    let keeps = Options {
        level_bytes: 3 << 20,
        level_deletes: u64::MAX,
        ..eighth()
    };
    let refusal = law(SMALL.0, SMALL.1, keeps, Edit::Moves).unwrap_err();
    assert!(
        refusal.starts_with("over 1.5 times live bytes after 3750 single edits"),
        "{refusal}"
    );
    println!("{refusal}");
}

#[test]
#[ignore = "hourly"]
fn hourly_bytes_on_disk_are_within_the_space_mark_after_30_000_single_edits() {
    for rows in [64_000, 512_000] {
        let began = std::time::Instant::now();
        let [fill, moved] = law(rows, 30_000, Options::default(), Edit::Moves).unwrap();
        let [_, kept] = law(rows, 30_000, Options::default(), Edit::Stands).unwrap();
        let harness = law(rows, 30_000, Options::default(), Edit::Harness).unwrap();
        // At 512,000 rows the harness's fill leaves a run of 61 MB under the oldest, and
        // the edits fill its level, which writes the oldest run once whatever its
        // deletes are: the figure there is a reading.
        let queue = queue_writes_what_edits_do(&harness, [&fill, &kept], 30_000);
        assert!(queue.is_ok() || rows == 512_000, "{queue:?}");
        for edited in [&moved, &kept] {
            assert!(edited.runs.len() <= 3, "a list at rest is under four runs");
        }
        moves_write_what_edits_do(&fill, &moved, &kept).unwrap();
        println!("{rows} rows: {:?}", began.elapsed());
    }
    // A reading with no bound: under the marks' sizes the live log a rest leaves, strict
    // commits each padded to a unit, is what the ratio is made of.
    let small = mark(SMALL.0, SMALL.1, Options::default(), Edit::Moves);
    let line = small[1].line("at the default sizes, after 3750 single edits");
    println!("{line}");
}
