//! Written room ahead of the log's end (LLP 1172.026.004.002.003 §4): on five closed loops
//! of 300 strict commits and their paced forms, the commits whose appended range lies in
//! blocks already written with zeros and synced, the fills a batch, the worker calls a
//! reply waits behind and the bytes written a batch. Counted, never timed.
use exact_store_api::{Batch, Durability, Refusal, Store, StoreDirectory};
use exact_store_file_host::{FillSeed, Handle, NativeDirectory};

#[allow(dead_code)]
#[path = "../comparison/values.rs"]
mod rows;
use rows::{EditKind, Row};

/// One loop: rows put before it, in batches, and the rows of each strict commit.
#[derive(Clone, Copy)]
pub(crate) struct Loop {
    pub name: &'static str,
    pub mixed: bool,
    pub rows: u32,
    pub width: u32,
}

pub(crate) const LOOPS: [Loop; 5] = [
    Loop {
        name: "one row",
        mixed: false,
        rows: 1_000,
        width: 1,
    },
    Loop {
        name: "ten rows",
        mixed: false,
        rows: 1_000,
        width: 10,
    },
    Loop {
        name: "100 small rows",
        mixed: false,
        rows: 1_000,
        width: 100,
    },
    Loop {
        name: "100 rows at 64,000",
        mixed: false,
        rows: 64_000,
        width: 100,
    },
    Loop {
        name: "100 mixed at 24,000",
        mixed: true,
        rows: 24_000,
        width: 100,
    },
];

pub(crate) const COMMITS: u32 = 300;

/// One strict commit: the live log and its physical end before and after, the written
/// room's end before it, the worker calls its reply waited behind, and the bytes written
/// and barriers made from the end of the previous reply to the end of this one.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Commit {
    pub file: u32,
    pub before: u64,
    pub after: u64,
    pub filled: u64,
    pub waited: u64,
    pub fills_waited: u64,
    pub written: u64,
    pub barriers: u64,
    /// The barriers the commit call itself made.
    pub commit_barriers: u64,
    pub fill_bytes: u64,
    pub fill_barriers: u64,
    /// The live log and its appended end when the batch's work ends, and its length.
    pub end: (u32, u64),
    pub extent: u64,
}

/// What the loop observed of the live log after it: its file, appended end and written
/// room's end.
fn live(h: &Handle) -> (u32, u64, u64) {
    let w = h.witnesses();
    (w.live, w.dead_prefix + w.live_span, w.filled)
}

fn request(batch: &Batch) -> (usize, usize) {
    batch
        .entries()
        .fold((4, 0), |(bytes, entries), (key, value)| {
            (
                bytes + 8 + key.len() + value.map_or(0, <[u8]>::len),
                entries + 1,
            )
        })
}

/// One worker call, counted, and whether it was a fill.
fn call(h: &mut Handle, waited: &mut u64, fills: &mut u64) -> bool {
    let before = h.witnesses().fills;
    let more = h.maintain().unwrap();
    *waited += 1;
    *fills += h.witnesses().fills - before;
    more
}

/// The service before an offer (LLP 1172.026.004.002.002 §3.3), as the comparison serves
/// it: a light request goes ahead of owed work eight in a row, a bulk one waits for it,
/// and a refused one waits for room.
pub(crate) fn offer(h: &mut Handle, batch: &Batch) -> Commit {
    let (bytes, entries) = request(batch);
    let mut c = Commit::default();
    let (mut waited, mut fills) = (0, 0);
    if bytes <= 65_536 && entries <= 32 {
        if !h.jump(false) {
            call(h, &mut waited, &mut fills);
        }
    } else {
        while h.commit_held(0, 0) {
            call(h, &mut waited, &mut fills);
        }
    }
    let mut io = (0, 0);
    let mut add = |x: exact_store_file_host::Io| {
        (io.0, io.1) = (io.0 + x.write_bytes, io.1 + x.sync_calls);
        x.sync_calls
    };
    loop {
        (c.file, c.before, c.filled) = live(h);
        add(h.take_io());
        let answer = h.commit(batch, Durability::Strict);
        c.commit_barriers = add(h.take_io());
        match answer {
            Ok(()) => break,
            Err(Refusal::Busy) => {
                while call(h, &mut waited, &mut fills) && h.commit_held(bytes, entries) {}
            }
            Err(e) => panic!("commit refused: {e:?}"),
        }
    }
    let (file, after, _) = live(h);
    assert_eq!(file, c.file, "a commit moved the live log");
    (c.after, c.waited, c.fills_waited) = (after, waited, fills);
    (c.written, c.barriers) = io;
    c
}

fn edit(l: Loop, n: u32) -> Batch {
    Batch::new((0..l.width).map(|i| {
        let index = u64::from(n) * u64::from(l.width) + u64::from(i);
        let id = (index * 7_919 % u64::from(l.rows)) as u32;
        Row::new(l.mixed, id).put(Some(n + 1), EditKind::Stamp)
    }))
    .unwrap()
}

/// Runs `l`, closed or paced (the worker reaches idle between replies), on `directory`.
pub(crate) fn run(
    directory: &NativeDirectory,
    l: Loop,
    paced: bool,
    seed: FillSeed,
) -> Vec<Commit> {
    let dir = tempfile::tempdir().unwrap();
    let mut h = directory.create(dir.path(), 1, 1).unwrap();
    h.seed_fill(seed);
    let chunk = if l.mixed { 350 } else { 1_000 };
    for (n, start) in (0..l.rows).step_by(chunk).enumerate() {
        let end = (start + chunk as u32).min(l.rows);
        let batch =
            Batch::new((start..end).map(|id| Row::new(l.mixed, id).put(None, EditKind::Stamp)))
                .unwrap();
        let mode = if (n + 1) % 10 == 0 {
            Durability::Strict
        } else {
            Durability::Relaxed
        };
        let (bytes, entries) = request(&batch);
        while h.commit_held(0, 0) {
            h.maintain().unwrap();
        }
        while h.commit(&batch, mode) == Err(Refusal::Busy) {
            while h.maintain().unwrap() && h.commit_held(bytes, entries) {}
        }
    }
    while h.maintain().unwrap() {}
    // Measure the small loops after the session has admitted its first small strict group.
    // The setup for the mixed loop stays the same as in the unfilled reading.
    if !l.mixed {
        // The first reply may cover the last relaxed load group.
        for id in 0..2 {
            let first = Batch::new([Row::new(false, id).put(Some(0), EditKind::Stamp)]).unwrap();
            offer(&mut h, &first);
        }
        while h.maintain().unwrap() {}
    }
    h.take_io();
    let mut commits = Vec::new();
    for n in 0..COMMITS {
        let was = h.witnesses();
        let mut c = offer(&mut h, &edit(l, n));
        if paced {
            let mut calls = 0;
            while h.maintain().unwrap() {
                calls += 1;
                assert!(calls < 100_000, "the worker never reached idle");
            }
        }
        let io = h.take_io();
        (c.written, c.barriers) = (c.written + io.write_bytes, c.barriers + io.sync_calls);
        let w = h.witnesses();
        (c.fill_bytes, c.fill_barriers) = (w.fill_bytes - was.fill_bytes, w.fills - was.fills);
        (c.end, c.extent) = ((w.live, w.dead_prefix + w.live_span), w.extent);
        commits.push(c);
    }
    directory.close(h).unwrap();
    commits
}

/// The fill unit and the room the rule keeps, as `native/fill.rs` states them.
pub(crate) const FILL: u64 = 512 << 10;
pub(crate) const AHEAD: u64 = 2 * FILL;
