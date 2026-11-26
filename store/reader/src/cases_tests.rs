//! The stated cases: directories built from the text by `writer_tests`, each with
//! the outcome LLP 1172.026.004.000 §4 to §7 gives it.

use std::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    sync::{Arc, OnceLock},
    vec,
    vec::Vec,
};

use crate::writer_tests::{
    entries, gapped, put_record, reseal, run, run_of, shape, Entry, Files, Log, Manifest, Run,
    MAGIC, SLOT,
};
use crate::{Outcome, Rule, Store};

pub(crate) struct Case {
    pub name: String,
    base: Arc<Files>,
    /// A file and an offset in it where one bit of `base` is flipped.
    flip: Option<(u32, usize)>,
    pub want: Outcome,
    /// Where the case damages one page below the root of a run's index.
    pub reads: Option<Reads>,
}

/// What a damaged page leaves to a reader that reads pages on demand: the key of a row
/// whose read reaches the page, and a row whose read passes beside it.
#[derive(Clone)]
pub(crate) struct Reads {
    pub reaches: Vec<u8>,
    pub beside: (Vec<u8>, Vec<u8>),
}

/// Long regions are flipped at every offset that is a multiple of this from their start.
pub(crate) const STRIDE: usize = 251;

impl Case {
    pub fn files(&self) -> Files {
        let mut files = (*self.base).clone();
        if let Some((file, at)) = self.flip {
            files.get_mut(&file).unwrap()[at] ^= 1 << (at % 8);
        }
        files
    }
}

#[derive(Default)]
pub(crate) struct Cases(Vec<Case>);

impl Cases {
    pub(crate) fn add(&mut self, name: &str, files: Files, want: Outcome) {
        self.push(name, Arc::new(files), None, want);
    }

    fn push(&mut self, name: &str, base: Arc<Files>, flip: Option<(u32, usize)>, want: Outcome) {
        assert!(
            self.0.iter().all(|c| c.name != name),
            "two cases are named {name}"
        );
        self.0.push(Case {
            name: name.into(),
            base,
            flip,
            want,
            reads: None,
        });
    }
}

pub(crate) fn put(key: &str, value: &str) -> Entry {
    (key.into(), Some(value.into()))
}

pub(crate) fn del(key: &str) -> Entry {
    (key.into(), None)
}

pub(crate) fn rows(pairs: &[(&str, &str)]) -> Vec<(Vec<u8>, Vec<u8>)> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).into(), (*v).into()))
        .collect()
}

/// Bytes none of which is zero, so a value can never read as padding.
pub(crate) fn fill(len: usize, salt: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(salt) | 1)
        .collect()
}

pub(crate) fn dir<const N: usize>(files: [(u32, Vec<u8>); N]) -> Files {
    BTreeMap::from(files)
}

pub(crate) fn cannot(rule: Rule) -> Outcome {
    Outcome::CannotRecover(rule)
}

/// The manifest initialization publishes first: no run, no log, epoch zero, log 2 reserved.
fn reservation() -> Manifest {
    Manifest {
        generation: 1,
        epoch: 0,
        next: 3,
        runs: vec![],
        logs: vec![],
        first: 1,
    }
}

/// The manifest that names log 2 for the writer of `epoch`.
fn live(epoch: u64) -> Manifest {
    Manifest {
        generation: 2,
        epoch,
        logs: vec![2],
        ..reservation()
    }
}

/// A directory after initialization: both publications and log 2.
fn started(log: &[u8]) -> Files {
    dir([
        (0, reservation().slot()),
        (1, live(7).slot()),
        (2, log.to_vec()),
    ])
}

/// The store `started` holds: epoch 7 and log 2.
pub(crate) fn store(pairs: &[(&str, &str)], last_commit: u64) -> Store {
    Store {
        rows: rows(pairs),
        epoch: 7,
        last_commit,
        runs: vec![],
        logs: vec![2],
        reserved: None,
        debris: vec![],
    }
}

pub(crate) fn holds(pairs: &[(&str, &str)], last_commit: u64) -> Outcome {
    Outcome::Store(store(pairs, last_commit))
}

/// The store a reservation alone holds: no rows, no writer, its first log reserved.
pub(crate) fn unclaimed(reserved: u32) -> Store {
    Store {
        epoch: 0,
        logs: vec![],
        reserved: Some(reserved),
        ..store(&[], 0)
    }
}

fn new_and_bootstrap(c: &mut Cases) {
    let first_unit = Log::new(0, 1).bytes;
    let unclaimed = || Outcome::Store(unclaimed(2));
    c.add("an empty directory", dir([]), Outcome::New);
    c.add(
        "two empty slots and an empty first log",
        dir([(0, vec![]), (1, vec![]), (2, vec![])]),
        Outcome::New,
    );
    c.add(
        "a reservation whose write left zeros",
        dir([(0, vec![0; SLOT])]),
        Outcome::New,
    );
    c.add(
        "a reservation cut inside the magic",
        dir([(0, MAGIC[..5].to_vec())]),
        Outcome::New,
    );
    c.add(
        "a reservation and no log",
        dir([(0, reservation().slot())]),
        unclaimed(),
    );
    for (name, log) in [
        ("an empty log", vec![]),
        ("a zeroed sector", vec![0; 512]),
        ("a zeroed first unit", vec![0; 4096]),
        (
            "a first unit cut at a sector boundary",
            first_unit[..512].to_vec(),
        ),
        ("a whole first unit", first_unit.clone()),
    ] {
        c.add(
            &format!("a reservation and {name}"),
            dir([(0, reservation().slot()), (2, log)]),
            unclaimed(),
        );
    }
    // This epoch makes the checksum of the epoch and first commit exactly zero.
    let zero_sum = Log::new(0xb8d1f83f, 1).bytes;
    assert_eq!(zero_sum[32..36], [0; 4]);
    for length in 32..=36 {
        let want = if length < 36 {
            cannot(Rule::FirstUnit)
        } else {
            Outcome::Store(Store {
                epoch: 0xb8d1f83f,
                ..self::unclaimed(2)
            })
        };
        c.add(
            &format!("a reserved log with a zero checksum and {length} bytes"),
            dir([(0, reservation().slot()), (2, zero_sum[..length].to_vec())]),
            want,
        );
    }
    let mut written = Log::new(0, 1);
    written.strict(&[put("a", "1")]);
    c.add(
        "a reservation and a first log that holds records",
        dir([(0, reservation().slot()), (2, written.bytes.clone())]),
        Outcome::Store(Store {
            rows: rows(&[("a", "1")]),
            last_commit: 1,
            ..self::unclaimed(2)
        }),
    );
    c.add(
        "a reservation and a zeroed log longer than a unit",
        dir([(0, reservation().slot()), (2, vec![0; 4097])]),
        Outcome::NotAByteStore,
    );
    let mut damaged = first_unit.clone();
    damaged[20] ^= 1;
    c.add(
        "a reservation and a first unit whose epoch record is damaged",
        dir([(0, reservation().slot()), (2, damaged)]),
        cannot(Rule::FirstUnit),
    );
    c.add(
        "the live manifest published",
        started(&first_unit),
        holds(&[], 0),
    );

    let destroy = Manifest {
        generation: 3,
        next: 4,
        first: 0,
        ..reservation()
    };
    let mut old = started(&written.bytes);
    old.insert(0, destroy.slot());
    let destroyed = Store {
        debris: vec![2],
        ..self::unclaimed(3)
    };
    c.add(
        "a destroyed store whose files remain",
        old.clone(),
        Outcome::Store(destroyed.clone()),
    );
    old.insert(3, first_unit);
    c.add(
        "a destroyed store with its new first log",
        old,
        Outcome::Store(destroyed),
    );
}

fn commits(c: &mut Cases) {
    let mut log = Log::new(0, 1);
    log.strict(&[put("a", "1"), put("b", "2")]);
    c.add(
        "one strict commit",
        started(&log.bytes),
        holds(&[("a", "1"), ("b", "2")], 1),
    );
    log.pad();
    c.add(
        "one strict commit padded to the boundary",
        started(&log.bytes),
        holds(&[("a", "1"), ("b", "2")], 1),
    );
    log.strict(&[del("a"), put("b", "3"), put("c", "")]);
    c.add(
        "a delete, a replaced value and an empty value",
        started(&log.bytes),
        holds(&[("b", "3"), ("c", "")], 2),
    );
    log.relaxed(&[put("d", "4")]).strict(&[]);
    c.add(
        "an empty strict commit is a record",
        started(&log.bytes),
        holds(&[("b", "3"), ("c", ""), ("d", "4")], 4),
    );

    let mut log = Log::new(0, 1);
    log.strict(&[put("a", "1"), put("a", "2"), del("b"), put("b", "3")]);
    c.add(
        "the last operation on a key in one record wins",
        started(&log.bytes),
        holds(&[("a", "2"), ("b", "3")], 1),
    );

    let mut log = Log::new(0, 1);
    log.relaxed(&[put("a", "1")])
        .relaxed(&[put("b", "2")])
        .strict(&[put("c", "3")]);
    log.strict(&[put("d", "4")]);
    assert_eq!(
        log.records[3].start, 8192,
        "the record after a flush begins on a boundary"
    );
    c.add(
        "a relaxed group, its flush and a later commit",
        started(&log.bytes),
        holds(&[("a", "1"), ("b", "2"), ("c", "3"), ("d", "4")], 4),
    );

    let big = |len, last_commit| {
        let value = fill(len, 3);
        let mut want = store(&[("z", "9")], last_commit);
        want.rows.insert(0, (b"a".to_vec(), value.clone()));
        (vec![(b"a".to_vec(), Some(value))], Outcome::Store(want))
    };
    for (name, len) in [("a unit", 5000), ("three units", 10_000)] {
        let (batch, want) = big(len, 2);
        let mut log = Log::new(0, 1);
        log.strict(&batch).strict(&[put("z", "9")]);
        c.add(
            &format!("a record crossing {name}"),
            started(&log.bytes),
            want,
        );
    }
    for (name, len, end) in [
        (
            "a record ending exactly on a boundary followed by one at that boundary",
            4057,
            8192,
        ),
        (
            "a record crossing a unit and ending on the next boundary",
            8145,
            12288,
        ),
    ] {
        let (batch, want) = big(len, 2);
        let mut log = Log::new(0, 1);
        log.relaxed(&batch).relaxed(&[put("z", "9")]);
        assert_eq!(log.records[1].start, end, "{name}");
        c.add(name, started(&log.bytes), want);
    }
    let (batch, _) = big(2000, 2);
    let mut log = Log::with_unit(0, 1, 9);
    log.strict(&batch).strict(&[put("z", "9")]);
    assert_eq!(log.records[1].start % 512, 0);
    c.add(
        "a log whose header declares a 512-byte unit",
        started(&log.bytes),
        Outcome::Unsupported { format: 1 },
    );
}

/// Three strict commits, each alone in its unit.
fn three() -> Log {
    let mut log = Log::new(0, 1);
    log.strict(&[put("a", "1")])
        .strict(&[put("b", "2")])
        .strict(&[put("c", "3")]);
    log
}

fn tails(c: &mut Cases) {
    let two = holds(&[("a", "1"), ("b", "2")], 2);
    let mut log = Log::new(0, 1);
    log.strict(&[put("a", "1")])
        .strict(&[put("b", "2")])
        .relaxed(&[put("c", "3")]);
    let third = log.records[2].clone();
    let mut cut = log.bytes.clone();
    cut.truncate(third.start + 20);
    c.add(
        "a flushed group followed by a record cut short",
        started(&cut),
        two.clone(),
    );
    let mut zeroed = log.bytes.clone();
    zeroed[third.clone()].fill(0);
    c.add(
        "a flushed group followed by a zeroed record",
        started(&zeroed),
        two.clone(),
    );
    let mut torn = log.bytes.clone();
    torn[third.start + 30..].fill(0xA5);
    c.add(
        "a flushed group followed by a record half overwritten",
        started(&torn),
        two.clone(),
    );

    let one = holds(&[("a", "1")], 1);
    let mut log = Log::new(0, 1);
    log.strict(&[put("a", "1")])
        .relaxed(&[put("b", "2")])
        .relaxed(&[put("c", "3")]);
    let hole = log.records[1].clone();
    log.bytes[hole].fill(0);
    c.add(
        "a record that follows a hole is not replayed",
        started(&log.bytes),
        one.clone(),
    );

    let mut log = Log::new(0, 1);
    log.strict(&[put("a", "1")]);
    log.relaxed(&[(b"b".to_vec(), Some(fill(4057, 5)))])
        .relaxed(&[put("c", "3")]);
    assert_eq!(log.records[2].start, 12288);
    log.bytes[8192 + 40] ^= 1;
    c.add(
        "an unflushed record at a later boundary proves nothing",
        started(&log.bytes),
        one.clone(),
    );

    let mut log = three();
    log.bytes[8192 + 30] ^= 1;
    c.add(
        "a later boundary record proves that a flushed record is gone",
        started(&log.bytes),
        cannot(Rule::LostFlushed),
    );
    let mut log = Log::new(0, 1);
    log.relaxed(&[put("a", "1")])
        .strict(&[put("b", "2")])
        .strict(&[put("c", "3")]);
    let second = log.records[1].start;
    log.bytes[second + 30] ^= 1;
    c.add(
        "the next unit boundary itself proves that a flushed record is gone",
        started(&log.bytes),
        cannot(Rule::LostFlushed),
    );
    let mut log = Log::new(0, 1);
    log.strict(&[put("a", "1")])
        .strict(&[(b"b".to_vec(), Some(fill(5000, 1)))]);
    log.strict(&[put("c", "3")]);
    assert_eq!(log.records[2].start, 16384);
    log.bytes[8192..12288].fill(0);
    c.add(
        "a record two units on proves that a zeroed unit was flushed",
        started(&log.bytes),
        cannot(Rule::LostFlushed),
    );

    let mut log = three();
    log.bytes.truncate(12288);
    log.bytes[8192 + 30] ^= 1;
    c.add(
        "damage in the last flushed group reads as a tail",
        started(&log.bytes),
        one.clone(),
    );
    let mut log = Log::new(0, 1);
    log.strict(&[put("a", "1")]);
    log.relaxed(&[put("b", "2")])
        .relaxed(&[put("c", "3")])
        .strict(&[put("d", "4")]);
    log.bytes[8192 + 30] ^= 1;
    c.add(
        "a later record of a damaged group inside a unit proves nothing",
        started(&log.bytes),
        one.clone(),
    );

    let mut log = Log::new(0, 1);
    log.strict(&[put("a", "1")]);
    let body = entries(&[put("b", "2")]);
    let mut wrong = log.bytes.clone();
    put_record(&mut wrong, 8192, 4096, (2, 1, !log.before), &body);
    c.add(
        "a record whose predecessor checksum is wrong is refused",
        started(&wrong),
        cannot(Rule::Sequence),
    );
    let mut skipped = log.bytes.clone();
    put_record(&mut skipped, 8192, 4096, (3, 1, log.before), &body);
    c.add(
        "a record whose number is not the next is refused",
        started(&skipped),
        cannot(Rule::Sequence),
    );

    let mut log = Log::new(0, 1);
    log.strict(&[(b"a".to_vec(), Some(fill(5000, 1)))]);
    log.bytes[8192 + 3] = 1;
    c.add(
        "a checksummed record with a nonzero continuation is refused",
        started(&log.bytes),
        cannot(Rule::Entries),
    );

    for through in [1, 2] {
        let mut log = Log::new(0, 1);
        put_record(&mut log.bytes, 4096, 4096, (1, through, log.before), &body);
        c.add(
            &format!("a checksummed record claims a flush through commit {through}"),
            started(&log.bytes),
            cannot(Rule::Sequence),
        );
    }

    // §5's successor rule, each way round. The record written at the boundary after
    // a flush wins over one that chains immediately after the accepted record.
    let mut log = Log::new(0, 1);
    log.strict(&[put("a", "1")]);
    let (end, before) = (log.bytes.len(), log.before);
    put_record(
        &mut log.bytes,
        end,
        4096,
        (2, 0, before),
        &entries(&[put("stale", "x")]),
    );
    let (end, sum) = put_record(&mut log.bytes, 8192, 4096, (2, 1, before), &body);
    put_record(
        &mut log.bytes,
        end,
        4096,
        (3, 1, sum),
        &entries(&[put("c", "3")]),
    );
    c.add(
        "the boundary record written after a flush is the successor",
        started(&log.bytes),
        holds(&[("a", "1"), ("b", "2"), ("c", "3")], 3),
    );
    let mut log = Log::new(0, 1);
    log.relaxed(&[put("a", "1")]).relaxed(&[put("b", "2")]);
    let (end, before) = (log.bytes.len(), log.before);
    put_record(
        &mut log.bytes,
        end,
        4096,
        (3, 0, before),
        &entries(&[put("c", "3")]),
    );
    put_record(
        &mut log.bytes,
        8192,
        4096,
        (3, 1, before),
        &entries(&[put("stale", "x")]),
    );
    c.add(
        "a boundary record that claims an older flush yields to the record immediately after",
        started(&log.bytes),
        holds(&[("a", "1"), ("b", "2"), ("c", "3")], 3),
    );

    for (name, body) in [
        ("an entry cut short", vec![1, 0, 9, 0, 0, 0, b'a']),
        ("an empty key", vec![0, 0, 0, 0, 0, 0]),
        ("a reserved key", entries(&[del("\0exact-store\0")])),
        (
            "a key of 1,025 bytes",
            entries(&[(vec![b'k'; 1025], Some(vec![]))]),
        ),
    ] {
        let mut log = Log::new(0, 1);
        put_record(&mut log.bytes, 4096, 4096, (1, 0, log.before), &body);
        c.add(
            &format!("a checksummed record that holds {name}"),
            started(&log.bytes),
            cannot(Rule::Entries),
        );
    }
}

fn slots(c: &mut Cases) {
    let mut log = Log::new(0, 1);
    log.strict(&[put("a", "1")]);
    let log = log.bytes;
    let valid = live(7).slot();
    let one = holds(&[("a", "1")], 1);
    let flipped = |at: usize| {
        let mut slot = valid.clone();
        slot[at] ^= 1;
        slot
    };
    let foreign = b"not a byte store".to_vec();
    let mut higher = valid.clone();
    higher[8] = 2;
    reseal(&mut higher, 0..12, 12);
    let others = [
        ("an older valid slot", Some(reservation().slot())),
        ("no file", None),
        ("an empty file", Some(vec![])),
        ("a zeroed slot", Some(vec![0; SLOT])),
        ("a foreign file", Some(foreign.clone())),
        ("a prefix of the magic", Some(MAGIC[..3].to_vec())),
        ("a manifest cut short", Some(valid[..40].to_vec())),
        ("a slot whose header checksum fails", Some(flipped(12))),
        ("a slot whose own checksum fails", Some(flipped(20))),
        ("a slot whose format is zero", Some(flipped(8))),
        ("a log's first unit in the slot", Some(Log::new(0, 1).bytes)),
    ];
    for (name, other) in &others {
        for (at, beside) in [(1, 0), (0, 1)] {
            let mut files = dir([(at, valid.clone()), (2, log.clone())]);
            files.extend(other.clone().map(|bytes| (beside, bytes)));
            c.add(
                &format!("the valid manifest in slot {at} beside {name}"),
                files,
                one.clone(),
            );
        }
    }
    let newer = Manifest {
        generation: 9,
        epoch: 8,
        ..live(0)
    };
    c.add(
        "the higher generation is in slot 0",
        dir([(0, newer.slot()), (1, valid.clone()), (2, log.clone())]),
        Outcome::Store(Store {
            epoch: 8,
            ..store(&[("a", "1")], 1)
        }),
    );
    c.add(
        "a manifest shorter than its slot beside a log",
        dir([(1, live(7).unpadded()), (2, log.clone())]),
        cannot(Rule::NoManifest),
    );
    c.add(
        "two slots at one generation that differ",
        dir([
            (
                0,
                Manifest {
                    epoch: 8,
                    ..live(0)
                }
                .slot(),
            ),
            (1, valid.clone()),
            (2, log.clone()),
        ]),
        cannot(Rule::Manifest),
    );

    let not = Outcome::NotAByteStore;
    c.add(
        "a foreign slot alone",
        dir([(0, foreign.clone()), (2, log.clone())]),
        not.clone(),
    );
    c.add(
        "a foreign slot beside a torn one",
        dir([(0, flipped(20)), (1, foreign.clone())]),
        not.clone(),
    );
    c.add(
        "zeros longer than a slot",
        dir([(0, vec![0; SLOT + 1])]),
        not,
    );
    let unsupported = Outcome::Unsupported { format: 2 };
    c.add(
        "a higher format beside a valid slot",
        dir([(0, higher.clone()), (1, valid.clone()), (2, log.clone())]),
        unsupported.clone(),
    );
    c.add(
        "a higher format alone",
        dir([(1, higher[..16].to_vec())]),
        unsupported.clone(),
    );
    c.add(
        "two torn slots beside a log",
        dir([(0, flipped(20)), (1, flipped(70)), (2, log.clone())]),
        cannot(Rule::NoManifest),
    );
    c.add(
        "two torn slots beside an empty file",
        dir([(0, flipped(20)), (1, valid[..40].to_vec()), (2, vec![])]),
        Outcome::New,
    );

    let named = |bytes: Vec<u8>| dir([(1, valid.clone()), (2, bytes)]);
    c.add(
        "a live manifest whose log is missing",
        dir([(1, valid.clone())]),
        cannot(Rule::Missing),
    );
    c.add(
        "a live manifest whose log is empty",
        named(vec![]),
        cannot(Rule::Header),
    );
    c.add(
        "a named log that is foreign",
        named(foreign.clone()),
        Outcome::NotAByteStore,
    );
    c.add(
        "a named log that is a run",
        named(run(&[], 0).bytes),
        cannot(Rule::FirstUnit),
    );
    let mut later = log.clone();
    later[8] = 2;
    reseal(&mut later, 0..12, 12);
    c.add("a named log of a higher format", named(later), unsupported);
    c.add(
        "a named log shorter than its unit",
        named(log[..512].to_vec()),
        cannot(Rule::FirstUnit),
    );
    let mut unit = Log::with_unit(0, 1, 13).bytes;
    unit.truncate(4096);
    c.add(
        "a named log whose unit is above 4,096 bytes",
        named(unit),
        Outcome::Unsupported { format: 1 },
    );

    let wrong = |manifest: Manifest, want| {
        let mut files = dir([(1, manifest.slot())]);
        files.extend((2..6).map(|n| (n, log.clone())));
        (files, want)
    };
    for (name, manifest, want) in [
        (
            "three logs",
            Manifest {
                next: 6,
                logs: vec![2, 3, 4],
                ..live(7)
            },
            Outcome::Unsupported { format: 1 },
        ),
        (
            "a run and no log",
            Manifest {
                runs: vec![(2, 60, 0)],
                logs: vec![],
                ..live(7)
            },
            cannot(Rule::NoManifest),
        ),
        (
            "a log at the next file number",
            Manifest {
                logs: vec![3],
                ..live(7)
            },
            cannot(Rule::NoManifest),
        ),
        (
            "a manifest slot as its log",
            Manifest {
                logs: vec![1],
                ..live(7)
            },
            cannot(Rule::NoManifest),
        ),
        (
            "one log twice",
            Manifest {
                logs: vec![2, 2],
                ..live(7)
            },
            cannot(Rule::NoManifest),
        ),
        (
            "no file to reserve",
            Manifest {
                next: 2,
                ..reservation()
            },
            cannot(Rule::NoManifest),
        ),
        (
            "a log that begins after its first commit",
            Manifest {
                first: 0,
                ..live(7)
            },
            cannot(Rule::NoManifest),
        ),
    ] {
        let (files, want) = wrong(manifest, want);
        c.add(&format!("a manifest that names {name}"), files, want);
    }

    let mut files = started(&log);
    files.extend([(5, foreign), (9, vec![])]);
    c.add(
        "files the manifest does not name are debris whatever they hold",
        files,
        Outcome::Store(Store {
            debris: vec![5, 9],
            ..store(&[("a", "1")], 1)
        }),
    );
    let mut ahead = Log::new(9, 1);
    ahead.strict(&[put("a", "1")]);
    c.add(
        "a log's first unit holds an epoch above the manifest's",
        started(&ahead.bytes),
        Outcome::Store(Store {
            epoch: 9,
            ..store(&[("a", "1")], 1)
        }),
    );
}

/// The manifest of a store with run 3 through commit 9, and its logs from commit 10.
fn merged(run: &Run, logs: &[u32]) -> Manifest {
    Manifest {
        generation: 6,
        epoch: 7,
        next: 6,
        runs: vec![run.named(3)],
        logs: logs.to_vec(),
        first: 10,
    }
}

fn with_run(run: &Run, manifest: Manifest, logs: &[&Log]) -> Files {
    let mut files = dir([(0, manifest.slot()), (3, run.bytes.clone())]);
    files.extend(
        manifest
            .logs
            .iter()
            .zip(logs)
            .map(|(n, log)| (*n, log.bytes.clone())),
    );
    files
}

/// Rows that fill several blocks, one of them larger than a block.
pub(crate) fn many() -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut rows: Vec<_> = (0..24u8)
        .map(|i| (format!("k{i:02}").into_bytes(), fill(200, i)))
        .collect();
    rows.push((b"m".to_vec(), fill(4200, 9)));
    rows.extend((0..6u8).map(|i| (format!("n{i}").into_bytes(), fill(50, i))));
    rows
}

fn runs(c: &mut Cases) {
    let over = |rows: &[(Vec<u8>, Vec<u8>)], last_commit: u64, logs: &[u32]| {
        Outcome::Store(Store {
            rows: rows.to_vec(),
            last_commit,
            runs: vec![3],
            logs: logs.to_vec(),
            ..store(&[], 0)
        })
    };
    let idle = Log::new(7, 10);
    let large = run(&many(), 9);
    assert!(large.blocks.len() >= 4 && large.blocks.iter().any(|b| b.len() > 4096));
    c.add(
        "a run of several blocks with an entry larger than a block",
        with_run(&large, merged(&large, &[5]), &[&idle]),
        over(&many(), 9, &[5]),
    );
    let packed = run_of(&[vec![put("a", "1"), put("bbbb", "2")]], shape(2, 4), 9);
    c.add(
        "a run records a maximum key that is not a block's first key",
        with_run(&packed, merged(&packed, &[5]), &[&idle]),
        over(&rows(&[("a", "1"), ("bbbb", "2")]), 9, &[5]),
    );
    let empty = run(&[], 9);
    assert_eq!(empty.bytes.len(), 60);
    let mut log = Log::new(7, 10);
    log.strict(&[put("a", "1")]);
    c.add(
        "an empty run under a log",
        with_run(&empty, merged(&empty, &[5]), &[&log]),
        over(&rows(&[("a", "1")]), 10, &[5]),
    );

    let small = run(&rows(&[("a", "1"), ("b", "2"), ("c", "3")]), 9);
    let mut log = Log::new(7, 10);
    log.strict(&[del("b"), put("c", "4"), put("d", "5")]);
    c.add(
        "a delete in a log hides a run's value",
        with_run(&small, merged(&small, &[5]), &[&log]),
        over(&rows(&[("a", "1"), ("c", "4"), ("d", "5")]), 10, &[5]),
    );
    let mut frozen = Log::new(6, 10);
    frozen
        .strict(&[del("a"), put("b", "6")])
        .strict(&[put("e", "7")]);
    let mut newer = Log::new(7, 12);
    newer.strict(&[put("a", "8"), del("e")]);
    c.add(
        "two logs named, the frozen one first",
        with_run(&small, merged(&small, &[4, 5]), &[&frozen, &newer]),
        over(&rows(&[("a", "8"), ("b", "6"), ("c", "3")]), 12, &[4, 5]),
    );
    c.add(
        "two logs named and the live one empty",
        with_run(
            &small,
            merged(&small, &[4, 5]),
            &[&frozen, &Log::new(7, 12)],
        ),
        over(&rows(&[("b", "6"), ("c", "3"), ("e", "7")]), 11, &[4, 5]),
    );

    let refused = |c: &mut Cases, name: &str, files: Files, rule| c.add(name, files, cannot(rule));
    refused(
        c,
        "two logs that leave a commit between them",
        with_run(
            &small,
            merged(&small, &[4, 5]),
            &[&frozen, &Log::new(7, 13)],
        ),
        Rule::Sequence,
    );
    let mut torn = frozen.clone();
    torn.bytes[8192 + 30] ^= 1;
    refused(
        c,
        "a frozen log that lost its last record",
        with_run(&small, merged(&small, &[4, 5]), &[&torn, &newer]),
        Rule::Sequence,
    );
    refused(
        c,
        "a run that ends before the manifest's first commit",
        with_run(
            &small,
            Manifest {
                first: 11,
                ..merged(&small, &[5])
            },
            &[&Log::new(7, 11)],
        ),
        Rule::RunFooter,
    );
    refused(
        c,
        "a run longer than the manifest records",
        with_run(
            &small,
            Manifest {
                runs: vec![(3, 60, small.footer_sum())],
                ..merged(&small, &[5])
            },
            &[&idle],
        ),
        Rule::RunFooter,
    );
    refused(
        c,
        "a run whose footer checksum is not the manifest's",
        with_run(
            &small,
            Manifest {
                runs: vec![(3, small.bytes.len() as u64, 7)],
                ..merged(&small, &[5])
            },
            &[&idle],
        ),
        Rule::RunFooter,
    );
    let mut files = with_run(&small, merged(&small, &[5]), &[&idle]);
    files.remove(&3);
    refused(
        c,
        "a live manifest whose run is missing",
        files,
        Rule::Missing,
    );

    // Runs no writer writes, with every checksum right. Each footer states the row
    // count and the longest key of its rows unless the case names the field it damages.
    let block = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| put(k, v)).collect::<Vec<_>>();
    for (name, shaped, rule) in [
        (
            "a delete",
            run_of(&[vec![put("a", "1"), del("b")]], shape(2, 1), 9),
            Rule::RunBlock,
        ),
        (
            "keys out of order",
            run_of(&[block(&[("b", "1"), ("a", "2")])], shape(2, 1), 9),
            Rule::RunBlock,
        ),
        (
            "a key repeated across blocks",
            run_of(
                &[block(&[("a", "1")]), block(&[("a", "2")])],
                shape(2, 1),
                9,
            ),
            Rule::RunIndex,
        ),
        (
            "two entries in a block above 4,096 bytes",
            run_of(
                &[vec![(b"a".to_vec(), Some(fill(4090, 1))), put("b", "2")]],
                shape(2, 1),
                9,
            ),
            Rule::RunBlock,
        ),
        (
            "a maximum key length that is shorter than a key in the block",
            run_of(&[block(&[("a", "1"), ("bbbb", "2")])], shape(2, 1), 9),
            Rule::RunBlock,
        ),
        (
            "a row count that is not its rows",
            run_of(&[block(&[("a", "1")])], shape(2, 1), 9),
            Rule::RunFooter,
        ),
        (
            "rows and a maximum key length of zero",
            run_of(&[block(&[("a", "1")])], shape(1, 0), 9),
            Rule::RunFooter,
        ),
        (
            "a maximum key length above 1,024",
            run_of(&[block(&[("a", "1")])], shape(1, 1025), 9),
            Rule::RunFooter,
        ),
        (
            // Open reads the footer and the index, so it refuses before any block is read.
            "a maximum key length that is shorter than the first key of a block with a delete",
            run_of(&[vec![put("bbbb", "1"), del("c")]], shape(2, 1), 9),
            Rule::RunFooter,
        ),
        (
            "a maximum key length of zero and a block with a delete",
            run_of(&[vec![put("a", "1"), del("b")]], shape(2, 0), 9),
            Rule::RunFooter,
        ),
    ] {
        refused(
            c,
            &format!("a run that holds {name}"),
            with_run(&shaped, merged(&shaped, &[5]), &[&idle]),
            rule,
        );
    }
    for (name, at, rule) in [
        (
            "an index entry whose block begins elsewhere",
            2,
            Rule::RunIndex,
        ),
        (
            "an index entry whose first key is not the block's",
            30,
            Rule::RunBlock,
        ),
    ] {
        let mut shaped = small.clone();
        shaped.bytes[small.index.start + at] ^= 1;
        let shaped = shaped.resealed();
        refused(
            c,
            &format!("a run that holds {name}"),
            with_run(&shaped, merged(&shaped, &[5]), &[&idle]),
            rule,
        );
    }
}

/// §5 and §7: each 4 MiB bound met exactly and passed by one byte. They are apart
/// from `cases` because each holds 4 MiB, so the comparison reads each once.
pub(crate) fn bounds() -> Vec<Case> {
    let mut c = Cases::default();
    for (name, excess) in [
        ("a record whose entries occupy 4 MiB with their headers", 0),
        ("a record whose entries occupy a byte more than 4 MiB", 1),
        ("a record whose payload alone occupies 4 MiB", 6),
    ] {
        let value = fill((4 << 20) - 7 + excess, 3);
        let mut log = Log::new(0, 1);
        log.strict(&[(b"a".to_vec(), Some(value.clone()))]);
        let want = if excess == 0 {
            let mut want = store(&[], 1);
            want.rows.push((b"a".to_vec(), value));
            Outcome::Store(want)
        } else {
            cannot(Rule::Entries)
        };
        c.add(name, started(&log.bytes), want);
    }
    let idle = Log::new(7, 10);
    let widest = |excess: usize| vec![(b"a".to_vec(), fill((4 << 20) - 7 + excess, 3))];
    let exact = run(&widest(0), 9);
    c.add(
        "a run that holds an entry of 4 MiB with its header",
        with_run(&exact, merged(&exact, &[5]), &[&idle]),
        Outcome::Store(Store {
            rows: widest(0),
            last_commit: 9,
            runs: vec![3],
            logs: vec![5],
            ..store(&[], 0)
        }),
    );
    let wider = run(&widest(1), 9);
    c.add(
        "a run that holds an entry a byte larger than 4 MiB",
        with_run(&wider, merged(&wider, &[5]), &[&idle]),
        cannot(Rule::RunIndex),
    );
    c.0
}

/// A store with a run, a frozen log and a live log whose second record crosses a unit.
pub(crate) fn reference() -> (Files, Run, Log, Log, Store) {
    let run = run(&many(), 9);
    let mut frozen = Log::new(6, 10);
    frozen
        .strict(&[put("a", "1"), del("k00")])
        .strict(&[put("b", "2")]);
    let mut newer = Log::new(7, 12);
    newer
        .strict(&[put("c", "3")])
        .strict(&[(b"d".to_vec(), Some(fill(5000, 4)))]);
    newer.strict(&[put("e", "5"), del("a")]);
    let mut files = with_run(&run, merged(&run, &[4, 5]), &[&frozen, &newer]);
    files.insert(1, files[&0].clone());
    files.remove(&0);
    let mut kept: BTreeMap<Vec<u8>, Vec<u8>> = many().into_iter().collect();
    kept.remove(&b"k00"[..]);
    kept.extend(rows(&[("b", "2"), ("c", "3"), ("e", "5")]));
    kept.insert(b"d".to_vec(), fill(5000, 4));
    let whole = Store {
        rows: kept.into_iter().collect(),
        last_commit: 14,
        runs: vec![3],
        logs: vec![4, 5],
        ..store(&[], 0)
    };
    (files, run, frozen, newer, whole)
}

/// Every byte of a short region, and of a long one its last and each `STRIDE`th.
fn each(range: core::ops::Range<usize>) -> BTreeSet<usize> {
    let step = if range.len() > 256 { STRIDE } else { 1 };
    let mut offsets: BTreeSet<usize> = range.clone().step_by(step).collect();
    offsets.extend(range.end.checked_sub(1));
    offsets
}

/// Twenty-eight rows under keys of 1,024 bytes. A block holds three of them and a page
/// three entries, so their run has ten blocks, four leaf pages, two pages above those
/// and a root: depth 3.
pub(crate) fn deep() -> Vec<(Vec<u8>, Vec<u8>)> {
    (0..28u8)
        .map(|i| {
            let mut key = format!("{i:02}").into_bytes();
            key.resize(1024, b'k');
            (key, vec![i])
        })
        .collect()
}

/// §7, "What reading a page verifies": a run of depth 3 with one page that fails the
/// rule, and the rows a reader of pages on demand reaches through it and beside it.
fn pages(c: &mut Cases) {
    let idle = Log::new(7, 10);
    let rows = deep();
    let sound = run(&rows, 9);
    let sizes: Vec<usize> = sound.pages.iter().map(|(page, _)| page.len()).collect();
    assert_eq!(sound.blocks.len(), 10);
    assert_eq!(
        (sound.depth, sizes[0], sizes[4], sizes[6]),
        (3, 3166, 3130, 2088)
    );
    assert_eq!(sizes.len(), 7);
    let files = |run: &Run| with_run(run, merged(run, &[5]), &[&idle]);
    let over = |rows: &[(Vec<u8>, Vec<u8>)]| {
        Outcome::Store(Store {
            rows: rows.to_vec(),
            last_commit: 9,
            runs: vec![3],
            logs: vec![5],
            ..store(&[], 0)
        })
    };
    c.add("a run of depth 3", files(&sound), over(&rows));
    let reads = |reaches: usize, beside: usize| {
        Some(Reads {
            reaches: rows[reaches].0.clone(),
            beside: rows[beside].clone(),
        })
    };
    // Leaf page `p` begins at row `9 * p`. The first three leaves are under the first
    // page above them and the fourth under the second. The last page is the root, which
    // every read reaches.
    let rows_at = [(0, 9), (9, 18), (18, 0), (27, 0), (0, 27), (27, 0)];
    let base = Arc::new(files(&sound));
    for (page, (span, _)) in sound.pages.iter().enumerate() {
        for at in each(span.clone()) {
            let name = format!("a flipped bit in page {page} of a run of depth 3 at 3:{at}");
            c.push(&name, base.clone(), Some((3, at)), cannot(Rule::RunIndex));
            c.0.last_mut().unwrap().reads = rows_at.get(page).and_then(|&(r, b)| reads(r, b));
        }
    }
    // Each of these keeps every checksum right, so only the page rule refuses it.
    let page = |n: usize| sound.pages[n].0.start;
    for (name, at, from, to) in [
        // The second entry of the first page above the leaves names the second leaf page
        // by `09kk…k`. Its last byte falls, and the leaf page still begins at `09kk…k`.
        (
            "a page whose first key is not the key its parent names it by",
            page(4) + 1042 + 18 + 1023,
            b'k',
            b'j',
        ),
        // The third entry of the second leaf page: `15kk…` becomes `19kk…`, above the
        // key `18kk…` that names the next leaf page.
        (
            "a page with a key at or above the key that names the next page",
            page(1) + 2 * 1054 + 30 + 1,
            b'5',
            b'9',
        ),
    ] {
        let mut shaped = sound.clone();
        assert_eq!(shaped.bytes[at], from);
        shaped.bytes[at] = to;
        let shaped = shaped.resealed();
        let name = format!("a run that holds {name}");
        c.add(&name, files(&shaped), cannot(Rule::RunIndex));
        c.0.last_mut().unwrap().reads = reads(9, 0);
    }
    // Bytes that no page holds between two levels. Where the upper of the two is the
    // root, the root's own rule refuses them. Below the root only a reading of every
    // page finds them.
    for (depth, rows) in [(2, &rows[..12]), (3, &rows[..])] {
        let shaped = gapped(rows, 9, 8);
        assert_eq!(shaped.depth, depth);
        let name = format!("a run of depth {depth} that holds bytes between its two lowest levels");
        c.add(&name, files(&shaped), cannot(Rule::RunIndex));
    }
}

/// One bit flipped at each offset of each region, with the outcome the region's rule gives.
fn flips(c: &mut Cases) {
    let (files, run, frozen, newer, whole) = reference();
    c.add(
        "the reference store",
        files.clone(),
        Outcome::Store(whole.clone()),
    );
    let base = Arc::new(files);
    let mut flip = |region: &str, file: u32, at: usize, want: Outcome| {
        let name = format!("a flipped bit in {region} at {file}:{at}");
        c.push(&name, base.clone(), Some((file, at)), want);
    };
    let whole = Outcome::Store(whole);

    for at in 0..SLOT {
        let (region, want) = match at {
            0..8 => ("the manifest's magic", Outcome::NotAByteStore),
            8..16 => ("the manifest's header", cannot(Rule::NoManifest)),
            16..80 => ("the manifest", cannot(Rule::NoManifest)),
            _ => ("the manifest's padding", cannot(Rule::NoManifest)),
        };
        flip(region, 1, at, want);
    }
    for (file, log) in [(4, &frozen), (5, &newer)] {
        for at in (0..36).chain(each(36..4096)) {
            let (region, want) = match at {
                0..8 => ("a log's magic", Outcome::NotAByteStore),
                8..16 => ("a log's header", cannot(Rule::Header)),
                16..36 => ("a log's epoch record", cannot(Rule::FirstUnit)),
                _ => ("a log's first unit's zeros", cannot(Rule::FirstUnit)),
            };
            flip(region, file, at, want);
        }
        let last = log.records.len() - 1;
        for (i, record) in log.records.iter().enumerate() {
            // A record with a later one at a boundary is proven lost. The last record of
            // the frozen log breaks the sequence, and the live log's last reads as a tail.
            let want = match (i == last, file) {
                (false, _) => cannot(Rule::LostFlushed),
                (true, 4) => cannot(Rule::Sequence),
                (true, _) => {
                    let Outcome::Store(mut cut) = whole.clone() else {
                        unreachable!()
                    };
                    cut.rows.retain(|(key, _)| key != b"e");
                    cut.rows.insert(0, (b"a".to_vec(), b"1".to_vec()));
                    cut.last_commit = 13;
                    Outcome::Store(cut)
                }
            };
            let crossing = record
                .clone()
                .filter(|at| at % 4096 < 8 && *at != record.start);
            let mut offsets = each(record.clone());
            offsets.extend(crossing);
            for at in offsets {
                let continuation =
                    at % 4096 < 8 && at != record.start && at / 4096 > record.start / 4096;
                if continuation {
                    flip("a log record continuation", file, at, cannot(Rule::Entries));
                } else {
                    flip("a log record", file, at, want.clone());
                }
            }
            let padding = record.end..record.end.next_multiple_of(4096).min(log.bytes.len());
            for at in padding.step_by(509) {
                flip("a log's padding", file, at, whole.clone());
            }
        }
    }
    for at in 0..16 {
        flip("the run's header", 3, at, cannot(Rule::Header));
    }
    for block in &run.blocks {
        for at in each(block.clone()) {
            flip("a run block", 3, at, cannot(Rule::RunBlock));
        }
    }
    for at in run.index.clone() {
        flip("the run's index", 3, at, cannot(Rule::RunIndex));
    }
    for at in run.index.end..run.bytes.len() {
        flip("the run's footer", 3, at, cannot(Rule::RunFooter));
    }
}

pub(crate) fn cases() -> &'static [Case] {
    static CASES: OnceLock<Vec<Case>> = OnceLock::new();
    CASES.get_or_init(|| {
        let mut c = Cases::default();
        new_and_bootstrap(&mut c);
        commits(&mut c);
        tails(&mut c);
        slots(&mut c);
        runs(&mut c);
        pages(&mut c);
        crate::list_cases_tests::lists(&mut c);
        flips(&mut c);
        c.0
    })
}

pub(crate) fn case(name: &str) -> &'static Case {
    cases()
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("no case is named {name}"))
}
