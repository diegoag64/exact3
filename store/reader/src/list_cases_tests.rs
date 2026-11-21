//! The stated cases of a list of runs: what LLP 1172.026.004.000 §6 gives a manifest
//! that names several, and §7 a run that holds deletes and a filter for each block.

use std::{collections::BTreeMap, format, vec, vec::Vec};

use crate::cases_tests::{cannot, del, dir, fill, many, put, store, Cases};
use crate::writer_tests::{
    filter, layer, reseal, run, run_of, run_stating, shape, Entry, Files, Log, Manifest, Run,
};
use crate::{Outcome, Rule, Store};

/// A manifest of generation 6 that names these runs, newest first, and these logs, oldest
/// first, with `first` as the first commit not in a run.
fn naming(runs: &[(u32, &Run)], logs: &[u32], first: u64) -> Manifest {
    Manifest {
        generation: 6,
        epoch: 7,
        next: 12,
        runs: runs
            .iter()
            .map(|(number, run)| run.named(*number))
            .collect(),
        logs: logs.to_vec(),
        first,
    }
}

/// A directory whose slot 0 is that manifest, with each file it names.
fn listed(runs: &[(u32, &Run)], logs: &[(u32, &Log)], first: u64) -> Files {
    let numbers: Vec<u32> = logs.iter().map(|(number, _)| *number).collect();
    let mut files = dir([(0, naming(runs, &numbers, first).slot())]);
    files.extend(runs.iter().map(|(n, run)| (*n, run.bytes.clone())));
    files.extend(logs.iter().map(|(n, log)| (*n, log.bytes.clone())));
    files
}

/// The store such a directory holds: these rows under the writer of epoch 7.
fn holding(pairs: &[(&str, &str)], last_commit: u64, runs: &[u32], logs: &[u32]) -> Store {
    Store {
        last_commit,
        runs: runs.to_vec(),
        logs: logs.to_vec(),
        ..store(pairs, 0)
    }
}

pub(crate) fn over(
    pairs: &[(&str, &str)],
    last_commit: u64,
    runs: &[u32],
    logs: &[u32],
) -> Outcome {
    Outcome::Store(holding(pairs, last_commit, runs, logs))
}

fn old_rows() -> Vec<Entry> {
    vec![put("a", "1"), put("b", "2"), put("c", "3"), put("d", "4")]
}

/// The runs most lists here are made from: four rows through commit 5, and over them a
/// put, a delete of an older row and a delete of no row through commit 9.
fn older() -> Run {
    layer(&old_rows(), 5)
}

fn newer() -> Run {
    layer(&[put("a", "5"), del("b"), del("f")], 9)
}

/// Runs 4 and 3, the newer first, under an empty log 8 that begins at commit 10.
fn pair(newer: &Run, older: &Run) -> Files {
    listed(&[(4, newer), (3, older)], &[(8, &Log::new(7, 10))], 10)
}

/// §6, "The list of runs": a key's state is its entry in the newest run that holds one,
/// and the logs are applied over that.
fn stores(c: &mut Cases) {
    let idle = Log::new(7, 10);
    let old = older();
    let new = layer(&[del("b"), put("c", "5"), put("e", ""), del("f")], 9);
    let two = [(4, &new), (3, &old)];
    c.add(
        "a list of two runs: a delete hides an older put beside an empty value",
        listed(&two, &[(8, &idle)], 10),
        over(
            &[("a", "1"), ("c", "5"), ("d", "4"), ("e", "")],
            9,
            &[4, 3],
            &[8],
        ),
    );
    let mut log = Log::new(7, 10);
    log.strict(&[put("b", "6"), del("a")]);
    let mut files = listed(&two, &[(8, &log)], 10);
    c.add(
        "a list of two runs under a log that puts a deleted key and deletes a put one",
        files.clone(),
        over(
            &[("b", "6"), ("c", "5"), ("d", "4"), ("e", "")],
            10,
            &[4, 3],
            &[8],
        ),
    );
    files.extend([(5, new.bytes[..40].to_vec()), (11, old.bytes.clone())]);
    let rows = [("b", "6"), ("c", "5"), ("d", "4"), ("e", "")];
    c.add(
        "a list of two runs beside runs that no manifest names",
        files,
        Outcome::Store(Store {
            debris: vec![5, 11],
            ..holding(&rows, 10, &[4, 3], &[8])
        }),
    );
    let gone = layer(&[del("a"), del("b"), del("c"), del("d")], 9);
    c.add(
        "a list of two runs, the newer all deletes",
        pair(&gone, &old),
        over(&[], 9, &[4, 3], &[8]),
    );

    let oldest = layer(&old_rows(), 3);
    let middle = layer(&[del("a"), del("b"), put("d", "5"), put("e", "6")], 6);
    let newest = layer(&[put("b", "7"), del("e"), put("g", "")], 9);
    let three = [(5, &newest), (4, &middle), (3, &oldest)];
    c.add(
        "a list of three runs: a put above a delete, and a delete at each newer level",
        listed(&three, &[(8, &idle)], 10),
        over(
            &[("b", "7"), ("c", "3"), ("d", "5"), ("g", "")],
            9,
            &[5, 4, 3],
            &[8],
        ),
    );
    let mut log = Log::new(7, 10);
    log.strict(&[del("c"), put("e", "8")]);
    c.add(
        "a list of three runs under a log",
        listed(&three, &[(8, &log)], 10),
        over(
            &[("b", "7"), ("d", "5"), ("e", "8"), ("g", "")],
            10,
            &[5, 4, 3],
            &[8],
        ),
    );

    let first = layer(
        &[
            put("a", "1"),
            put("b", "2"),
            put("c", "3"),
            put("d", "4"),
            put("e", "5"),
        ],
        2,
    );
    let second = layer(&[del("a"), put("b", "6"), del("e")], 5);
    let third = layer(&[put("a", "7"), del("b"), put("f", "")], 7);
    let fourth = layer(&[del("a"), del("c"), put("e", "8"), put("g", "")], 9);
    let four = [(6, &fourth), (5, &third), (4, &second), (3, &first)];
    c.add(
        "a list of four runs with deletes at every level but the oldest",
        listed(&four, &[(8, &idle)], 10),
        over(
            &[("d", "4"), ("e", "8"), ("f", ""), ("g", "")],
            9,
            &[6, 5, 4, 3],
            &[8],
        ),
    );
    let mut frozen = Log::new(6, 10);
    frozen.strict(&[put("a", "9"), del("d")]);
    let mut live = Log::new(7, 11);
    live.strict(&[del("f"), put("b", "10")]);
    c.add(
        "a list of four runs under a frozen log and a live one",
        listed(&four, &[(7, &frozen), (8, &live)], 10),
        over(
            &[("a", "9"), ("b", "10"), ("e", "8"), ("g", "")],
            11,
            &[6, 5, 4, 3],
            &[7, 8],
        ),
    );

    let under = run(&many(), 4);
    let entries: Vec<Entry> = (0..40u8)
        .map(|i| {
            let key = format!("k{i:02}").into_bytes();
            (key, (i % 3 != 0).then(|| fill(400, i)))
        })
        .collect();
    let above = layer(&entries, 9);
    assert!(above.blocks.len() >= 3 && under.blocks.len() >= 4);
    let mut kept: BTreeMap<Vec<u8>, Vec<u8>> = many().into_iter().collect();
    for (key, value) in entries {
        match value {
            Some(value) => kept.insert(key, value),
            None => kept.remove(&key),
        };
    }
    c.add(
        "a list of two runs of several blocks, the newer with deletes in each",
        pair(&above, &under),
        Outcome::Store(Store {
            rows: kept.into_iter().collect(),
            ..holding(&[], 9, &[4, 3], &[8])
        }),
    );
}

/// §7: a delete is an entry only of a run whose footer counts one, the oldest run counts
/// none, and a footer's count is the number of deletes in its blocks. Each run here has
/// every checksum right.
fn deletes(c: &mut Cases) {
    let (old, new) = (older(), newer());
    let held = [vec![put("a", "1"), del("b")]];
    let uncounted = |last| run_of(&held, shape(2, 1), last);
    let counted = |last| run_stating(&held, shape(2, 1), 1, last);
    let puts = [vec![put("a", "1"), put("b", "2")]];
    let two = [vec![del("a"), del("b"), put("c", "3")]];
    for (name, files, rule) in [
        (
            "a list whose oldest run holds a delete that its footer does not count",
            pair(&new, &uncounted(5)),
            Rule::RunBlock,
        ),
        (
            "a list whose oldest run holds a delete that its footer counts",
            pair(&new, &counted(5)),
            Rule::RunFooter,
        ),
        (
            "an only run that holds a delete that its footer counts",
            listed(&[(3, &counted(9))], &[(8, &Log::new(7, 10))], 10),
            Rule::RunFooter,
        ),
        (
            "a list whose oldest run counts a delete and holds none",
            pair(&new, &run_stating(&puts, shape(2, 1), 1, 5)),
            Rule::RunFooter,
        ),
        (
            "a list whose newer run holds a delete that its footer does not count",
            pair(&uncounted(9), &old),
            Rule::RunBlock,
        ),
        (
            "a list whose newer run counts two deletes and holds one",
            pair(&run_stating(&held, shape(2, 1), 2, 9), &old),
            Rule::RunFooter,
        ),
        (
            "a list whose newer run counts one delete and holds two",
            pair(&run_stating(&two, shape(3, 1), 1, 9), &old),
            Rule::RunFooter,
        ),
        (
            "a list whose newer run counts more deletes than it has rows",
            pair(&run_stating(&[vec![del("a")]], shape(1, 1), 2, 9), &old),
            Rule::RunFooter,
        ),
    ] {
        c.add(name, files, cannot(rule));
    }
}

/// A filter with the lowest bit set that `bits` leaves clear.
fn one_more(mut bits: [u8; 16]) -> [u8; 16] {
    let clear = (0..128).find(|bit| bits[bit / 8] >> (bit % 8) & 1 == 0);
    let bit = clear.expect("a block's keys leave a bit clear");
    bits[bit / 8] |= 1 << (bit % 8);
    bits
}

/// §7, "The filter": a filter that is not exactly the bits its block's keys set, under
/// checksums that hold from the leaf page through each page above it and the footer to
/// the manifest's copy of the footer's checksum.
fn filters(c: &mut Cases) {
    let (old, new) = (older(), newer());
    let keys = |run: &[&str]| -> Vec<Vec<u8>> { run.iter().map(|key| (*key).into()).collect() };
    let whole = filter(&keys(&["a", "b", "f"]));
    let partial = filter(&keys(&["a", "f"]));
    assert_ne!(whole, partial, "the delete's key sets a bit of its own");
    assert_eq!(new.bytes[new.filters[0]..][..16], whole);
    let omits = new.clone().filtered(0, partial);
    assert_ne!(omits.footer_sum(), new.footer_sum());
    let mut absent = pair(&omits, &old);
    absent.remove(&3);
    for (name, files, rule) in [
        (
            "a filter that omits the key of a delete in its block",
            pair(&omits, &old),
            Rule::RunBlock,
        ),
        (
            "a filter with one bit more than its block's keys set",
            pair(&new.clone().filtered(0, one_more(whole)), &old),
            Rule::RunBlock,
        ),
        (
            "a filter of no bits over a block in the oldest run",
            pair(&new, &old.clone().filtered(0, [0; 16])),
            Rule::RunBlock,
        ),
        // A damaged block does not refuse the open, and each of these does.
        (
            "a filter that omits a key in the newest run of a list out of order",
            pair(&omits, &layer(&old_rows(), 9)),
            Rule::Sequence,
        ),
        (
            "a filter that omits a key in the newest run of a list whose oldest is absent",
            absent,
            Rule::Missing,
        ),
        (
            "a filter that omits a key under a log that begins after the first commit",
            listed(&[(4, &omits), (3, &old)], &[(8, &Log::new(7, 11))], 10),
            Rule::Sequence,
        ),
    ] {
        c.add(name, files, cannot(rule));
    }

    let rows = crate::cases_tests::deep();
    let sound = run(&rows, 9);
    assert_eq!((sound.depth, sound.filters.len()), (3, 10));
    // Block 4 holds rows 12 to 14, under the second leaf page.
    let held: Vec<Vec<u8>> = rows[12..15].iter().map(|(key, _)| key.clone()).collect();
    let whole = filter(&held);
    let partial = filter(&held[..2]);
    assert_ne!(whole, partial);
    assert!((sound.pages[1].0).contains(&sound.filters[4]));
    for (name, bits) in [
        ("that omits a key its block holds", partial),
        ("with one bit too many", one_more(whole)),
    ] {
        let shaped = sound.clone().filtered(4, bits);
        c.add(
            &format!("a filter in a run of depth 3 {name}"),
            listed(&[(3, &shaped)], &[(8, &Log::new(7, 10))], 10),
            cannot(Rule::RunBlock),
        );
    }
}

/// §6, "The list of runs", and §7, "What an open verifies": the newest run ends one
/// commit before the manifest's first, and each other below the run listed before it.
fn orders(c: &mut Cases) {
    let idle = Log::new(7, 10);
    let at = |key: &str, last| layer(&[put(key, "1")], last);
    let (nine, five, two) = (at("a", 9), at("b", 5), at("c", 2));
    c.add(
        "a list of three runs in order",
        listed(&[(5, &nine), (4, &five), (3, &two)], &[(8, &idle)], 10),
        over(&[("a", "1"), ("b", "1"), ("c", "1")], 9, &[5, 4, 3], &[8]),
    );
    let mut absent = listed(&[(5, &nine), (4, &five), (3, &two)], &[(8, &idle)], 10);
    absent.remove(&4);
    for (name, files, rule) in [
        (
            "a list of three runs whose two older are swapped",
            listed(&[(5, &nine), (3, &two), (4, &five)], &[(8, &idle)], 10),
            Rule::Sequence,
        ),
        (
            "a list of two runs that end at one commit",
            pair(&nine, &at("b", 9)),
            Rule::Sequence,
        ),
        (
            "a list of two runs whose older ends above the newer",
            listed(&[(4, &five), (3, &nine)], &[(8, &Log::new(7, 6))], 6),
            Rule::Sequence,
        ),
        // The run listed first is the newest, and it does not end where the manifest's
        // first commit puts it.
        (
            "a list of two runs swapped",
            pair(&five, &nine),
            Rule::RunFooter,
        ),
        (
            "a list whose newest run ends two commits before the manifest's first",
            pair(&at("a", 8), &five),
            Rule::RunFooter,
        ),
        (
            "a list whose newest run ends at the manifest's first commit",
            pair(&at("a", 10), &five),
            Rule::RunFooter,
        ),
        ("a list whose middle run is absent", absent, Rule::Missing),
    ] {
        c.add(name, files, cannot(rule));
    }
    let mut files = pair(&nine, &five);
    files.remove(&3);
    c.add(
        "a list whose oldest run is absent",
        files,
        cannot(Rule::Missing),
    );
}

/// §6: the slot's bounds and what a valid manifest states of its runs.
fn manifests(c: &mut Cases) {
    let idle = Log::new(7, 10);
    let runs: Vec<Run> = (0..5u8)
        .map(|i| layer(&[put(&format!("r{i}"), "1")], 1 + 2 * u64::from(i)))
        .collect();
    // Runs 7 down to 3, the newest first.
    let named: Vec<(u32, &Run)> = (3..8).zip(&runs).rev().collect();
    let mut files = listed(&named, &[(8, &idle)], 10);
    files.extend([(9, idle.bytes.clone()), (10, idle.bytes.clone())]);
    let slot = |runs: &[(u32, &Run)], logs: &[u32]| naming(runs, logs, 10).slot();
    let with = |slot: Vec<u8>| {
        let mut files = files.clone();
        files.insert(0, slot);
        files
    };
    let torn = cannot(Rule::NoManifest);
    assert_eq!(files[&0].len(), 184);
    c.add(
        "a manifest that names four runs and three logs",
        with(slot(&named[..4], &[8, 9, 10])),
        Outcome::Unsupported { format: 1 },
    );
    let (newest, older) = (named[0], named[1]);
    let short = Manifest {
        runs: vec![(7, 59, newest.1.footer_sum())],
        ..naming(&[], &[8], 10)
    };
    let unpublished = Manifest {
        first: 2,
        ..naming(&[], &[8], 10)
    };
    for (name, slot) in [
        ("one run twice", slot(&[newest, (7, older.1)], &[8])),
        (
            "one file as a run and as a log",
            slot(&[newest, (8, older.1)], &[8]),
        ),
        (
            "a run at the next file number",
            slot(&[(12, newest.1)], &[8]),
        ),
        ("a manifest slot as a run", slot(&[(1, newest.1)], &[8])),
        ("a run shorter than an empty run", short.slot()),
        ("no run and a first commit of 2", unpublished.slot()),
    ] {
        c.add(
            &format!("a manifest that names {name}"),
            with(slot),
            torn.clone(),
        );
    }
}

/// §6, "What a slot's counts may be": a count of runs of 5 to 7 fits the slot beside the
/// logs the sum leaves room for. Five and six are read as lists, and decide against the
/// other slot by their generation as any slot does. Seven is reserved, and so is a count
/// of logs of 3 to 16: a slot that states one under a right checksum refuses the read as
/// format 1, whatever the other slot holds. Under a wrong checksum, or with counts that
/// do not fit, it is torn and the other slot decides.
fn reserved(c: &mut Cases) {
    let idle = Log::new(7, 14);
    let runs: Vec<Run> = (0..8u8)
        .map(|i| layer(&[put(&format!("r{i}"), "1")], 1 + 2 * u64::from(i)))
        .collect();
    // Runs 9 down to 2, the newest first: 9 ends at commit 15 and 8 at commit 13.
    let named: Vec<(u32, &Run)> = (2..10).zip(&runs).rev().collect();
    let mut files = listed(&named[1..], &[(10, &idle)], 14);
    files.insert(9, runs[7].bytes.clone());
    files.remove(&0);
    let slot = |runs: &[(u32, &Run)], logs: &[u32]| naming(runs, logs, 16).slot();
    // The store before run 9 was listed: runs 8 to 5 under log 10, through commit 13.
    let four = |generation| Manifest {
        generation,
        ..naming(&named[1..5], &[10], 14)
    };
    let rows = [("r3", "1"), ("r4", "1"), ("r5", "1"), ("r6", "1")];
    let older = Outcome::Store(Store {
        debris: vec![2, 3, 4, 9],
        ..holding(&rows, 13, &[8, 7, 6, 5], &[10])
    });
    let beside = |slot: Vec<u8>, generation: Option<u64>| {
        let mut files = files.clone();
        files.insert(0, slot);
        files.extend(generation.map(|generation| (1, four(generation).slot())));
        files
    };
    let unsupported = Outcome::Unsupported { format: 1 };
    // Five and six of the runs under log 10, from run 8 down: a list this reader reads,
    // which holds a row for each run it names and leaves the other runs as debris.
    for (count, word) in [(5usize, "five"), (6, "six")] {
        let stated = naming(&named[1..=count], &[10], 14).slot();
        assert_eq!(stated.len(), 184);
        let keys: Vec<_> = (7 - count..7).map(|i| format!("r{i}")).collect();
        let rows: Vec<_> = keys.iter().map(|key| (key.as_str(), "1")).collect();
        let listed: Vec<u32> = (9 - count as u32..9).rev().collect();
        let longer = Outcome::Store(Store {
            debris: (2..9 - count as u32).chain([9]).collect(),
            ..holding(&rows, 13, &listed, &[10])
        });
        for (place, generation, want) in [
            ("", None, &longer),
            (" beside an older slot that names four", Some(5), &longer),
            (" beside a newer slot that names four", Some(7), &older),
        ] {
            c.add(
                &format!("a slot that names {word} runs{place}"),
                beside(stated.clone(), generation),
                want.clone(),
            );
        }
    }
    let seven = slot(&named[..7], &[10]);
    assert_eq!(seven.len(), 184);
    for (place, generation) in [
        ("", None),
        (" beside an older slot that names four", Some(5)),
        (" beside a newer slot that names four", Some(7)),
    ] {
        c.add(
            &format!("a slot that names seven runs{place}"),
            beside(seven.clone(), generation),
            unsupported.clone(),
        );
    }
    // A slot that is no byte store's file decides nothing beside a reserved one.
    let mut foreign = beside(seven, None);
    foreign.insert(1, b"another file".to_vec());
    c.add(
        "a slot that names seven runs beside a foreign slot",
        foreign,
        unsupported.clone(),
    );
    // The most logs that fit beside each count, which fill the slot.
    for (count, logs, name) in [
        (5, 3, "five runs and three logs"),
        (5, 12, "five runs and twelve logs"),
        (6, 8, "six runs and eight logs"),
        (7, 4, "seven runs and four logs"),
    ] {
        let logs: Vec<u32> = (10..10 + logs).collect();
        let stated = slot(&named[..count], &logs);
        assert_eq!(stated.len(), 184);
        c.add(
            &format!("a slot that names {name} beside an older slot that names four"),
            beside(stated, Some(5)),
            unsupported.clone(),
        );
    }
    let five = slot(&named[..5], &[10]);
    let flipped = |at: usize| {
        let mut bytes = five.clone();
        bytes[at] ^= 1;
        bytes
    };
    // Eight runs fill the slot with no log, and seven leave room for four.
    let mut five_logs = slot(&named[..7], &[10, 11, 12, 13]);
    five_logs[152] = 5;
    let mut longer = five.clone();
    longer.push(0);
    for (name, slot) in [
        ("five runs under a checksum that fails", flipped(140)),
        ("five runs and has a damaged run", flipped(47)),
        ("five runs and has a byte after its checksum", flipped(183)),
        ("five runs and is 185 bytes", longer),
        ("eight runs and no log", slot(&named, &[])),
        ("seven runs and states five logs", five_logs),
    ] {
        assert!(slot.len() >= 184);
        c.add(
            &format!("a slot that names {name} beside an older slot that names four"),
            beside(slot.clone(), Some(5)),
            older.clone(),
        );
        c.add(
            &format!("a slot that names {name}"),
            beside(slot, None),
            cannot(Rule::NoManifest),
        );
    }
    let later = slot(&named[..4], &[10]);
    later_headers(c, &beside, &later, &four(5).slot(), &older);
}

/// A file's header as a later build of format 1 might write it, under a header checksum
/// that holds (`sealed`) or the one the file had, and a manifest's checksum that holds.
fn headed(bytes: &[u8], kind: u8, unit: u8, sealed: bool) -> Vec<u8> {
    let mut bytes = bytes.to_vec();
    (bytes[10], bytes[11]) = (kind, unit);
    if sealed {
        reseal(&mut bytes, 0..12, 12);
    }
    if bytes.len() == 184 {
        reseal(&mut bytes, 0..120, 120);
    }
    bytes
}

/// §4, rule 4: under a header checksum that holds, format 1 with a kind or a byte 11 this
/// build does not write is format 1 that this reader does not read. In a slot it refuses
/// the read whatever the other slot holds, and in a file the manifest names it refuses
/// it too. Under a wrong header checksum the header is damaged, and a slot under a log's
/// or a run's header is torn. A numbered file no manifest names is debris, unread.
fn later_headers(
    c: &mut Cases,
    beside: &dyn Fn(Vec<u8>, Option<u64>) -> Files,
    later: &[u8],
    four: &[u8],
    older: &Outcome,
) {
    let unsupported = Outcome::Unsupported { format: 1 };
    for (kind, unit) in [(0, 0), (4, 0), (255, 0), (4, 12), (1, 1), (1, 12), (3, 1)] {
        let name = format!("a manifest slot whose header states kind {kind} and byte 11 of {unit}");
        let slot = headed(later, kind, unit, true);
        for (place, generation) in [
            ("", None),
            (" beside an older slot that names four", Some(5)),
            (" beside a newer slot that names four", Some(7)),
        ] {
            let files = beside(slot.clone(), generation);
            c.add(&format!("{name}{place}"), files, unsupported.clone());
        }
        let mut foreign = beside(slot, None);
        foreign.insert(1, b"another file".to_vec());
        let beside_foreign = format!("{name} beside a foreign slot");
        c.add(&beside_foreign, foreign, unsupported.clone());
        let name = format!("{name} under a header checksum that fails");
        let slot = headed(later, kind, unit, false);
        c.add(
            &format!("{name} beside an older slot that names four"),
            beside(slot.clone(), Some(5)),
            older.clone(),
        );
        c.add(&name, beside(slot, None), cannot(Rule::NoManifest));
    }
    for (kind, unit, name) in [(2, 12, "a log's header"), (3, 0, "a run's header")] {
        c.add(
            &format!("a manifest slot under {name} beside an older slot that names four"),
            beside(headed(later, kind, unit, true), Some(5)),
            older.clone(),
        );
    }
    // The store of four runs alone: runs 8 to 5 under log 10, and file 9 that it does
    // not name.
    let store = beside(four.to_vec(), None);
    let heads = |file: u32, kind, unit| {
        let mut files = store.clone();
        let bytes = headed(&files[&file], kind, unit, true);
        files.insert(file, bytes);
        files
    };
    for (kind, unit) in [(0, 0), (4, 0), (255, 0), (3, 1), (1, 1)] {
        for (file, place) in [(8, "newest"), (5, "oldest")] {
            c.add(
                &format!(
                    "the {place} named run under a header of kind {kind} and byte 11 of {unit}"
                ),
                heads(file, kind, unit),
                unsupported.clone(),
            );
        }
    }
    for (kind, unit) in [(0, 0), (4, 12), (2, 13), (2, 0), (1, 12)] {
        c.add(
            &format!("a named log under a header of kind {kind} and byte 11 of {unit}"),
            heads(10, kind, unit),
            unsupported.clone(),
        );
    }
    c.add(
        "a named run under a log's header",
        heads(8, 2, 12),
        cannot(Rule::Header),
    );
    c.add(
        "a named log under a manifest's header",
        heads(10, 1, 0),
        cannot(Rule::FirstUnit),
    );
    for (kind, unit) in [(0, 0), (4, 0), (3, 1), (2, 13)] {
        c.add(
            &format!("an unnamed file under a header of kind {kind} and byte 11 of {unit}"),
            heads(9, kind, unit),
            older.clone(),
        );
    }
}

/// §7, "What reading a page verifies": a page above names pages of 35 bytes or more.
/// A block here holds one row. Four leaf pages hold four blocks each, under keys whose
/// lengths leave no room for a fifth entry, and the last block, under the key `z`, has a
/// leaf page of 35 bytes to itself. Each run is the one "The tree's shape" has a writer
/// write for these blocks.
fn small_pages(c: &mut Cases) {
    let idle = Log::new(7, 10);
    for (first, name, want) in [
        // The five leaf entries of the page above fit in one page, which is the root.
        (1000, "a run whose root names a leaf page of 35 bytes", None),
        // They do not, so the last has a page of its own above the leaves, of 23 bytes: one
        // entry of a one-byte key and the checksum.
        (
            1001,
            "a run whose root names a page above the leaves of 23 bytes",
            None,
        ),
    ] {
        let mut held: Vec<(Vec<u8>, Vec<u8>)> = (0..16u8)
            .map(|i| {
                let mut key = format!("{i:02}").into_bytes();
                let length = if i % 4 == 0 { first } else { 981 };
                key.resize(length, b'k');
                (key, vec![i])
            })
            .collect();
        held.push((b"z".to_vec(), vec![16]));
        let blocks: Vec<Vec<Entry>> = held
            .iter()
            .cloned()
            .map(|(key, value)| vec![(key, Some(value))])
            .collect();
        let shaped = run_of(&blocks, shape(17, first as u64), 9);
        let sizes: Vec<usize> = shaped.pages.iter().map(|(page, _)| page.len()).collect();
        // Five leaf pages, the last of 35 bytes, then one page above them or two and a root.
        let above = if first == 1001 {
            &[4080, 23, 1042][..]
        } else {
            &[4095][..]
        };
        assert_eq!((sizes[4], &sizes[5..]), (35, above));
        let whole = Store {
            rows: held,
            ..holding(&[], 9, &[3], &[8])
        };
        c.add(
            name,
            listed(&[(3, &shaped)], &[(8, &idle)], 10),
            want.map_or(Outcome::Store(whole), cannot),
        );
    }
}

/// §6, "The list of runs", at the most this build lists: six runs, and five. Key `a` is
/// put, deleted, put, deleted and put again down the list; `k` is put in each of the
/// five older runs and deleted in the newest; `x` is deleted and held by no run.
fn longest(c: &mut Cases) {
    let layers = [
        layer(
            &[
                put("a", "1"),
                put("b", "2"),
                put("c", "3"),
                put("d", "4"),
                put("e", "5"),
                put("f", "6"),
                put("k", "1"),
            ],
            2,
        ),
        layer(&[del("a"), put("b", "7"), del("f"), put("k", "2")], 4),
        layer(&[put("a", "8"), del("c"), put("g", ""), put("k", "3")], 6),
        layer(&[del("a"), del("b"), put("h", "9"), put("k", "4")], 8),
        layer(&[put("b", "10"), del("d"), del("g"), put("k", "5")], 10),
        layer(
            &[put("a", "11"), put("c", "12"), del("h"), del("k"), del("x")],
            12,
        ),
    ];
    // Runs 8 down to 3, the newest first.
    let named: Vec<(u32, &Run)> = (3..9).zip(&layers).rev().collect();
    c.add(
        "a list of six runs: the newest entry of each key wins through all six",
        listed(&named, &[(9, &Log::new(7, 13))], 13),
        over(
            &[("a", "11"), ("b", "10"), ("c", "12"), ("e", "5")],
            12,
            &[8, 7, 6, 5, 4, 3],
            &[9],
        ),
    );
    c.add(
        "a list of five runs: a put under four newer runs, and a delete over four older",
        listed(&named[1..], &[(9, &Log::new(7, 11))], 11),
        over(
            &[("b", "10"), ("e", "5"), ("h", "9"), ("k", "5")],
            10,
            &[7, 6, 5, 4, 3],
            &[9],
        ),
    );
    let mut frozen = Log::new(6, 13);
    frozen.strict(&[put("d", "13"), del("e")]);
    let mut live = Log::new(7, 14);
    live.strict(&[del("a"), put("f", "14")]);
    c.add(
        "a list of six runs under a frozen log and a live one",
        listed(&named, &[(9, &frozen), (10, &live)], 13),
        over(
            &[("b", "10"), ("c", "12"), ("d", "13"), ("f", "14")],
            14,
            &[8, 7, 6, 5, 4, 3],
            &[9, 10],
        ),
    );
    // The order is checked through the whole list: the fifth run ends above the fourth.
    let mut swapped = named.clone();
    swapped.swap(3, 4);
    c.add(
        "a list of six runs whose fourth and fifth are swapped",
        listed(&swapped, &[(9, &Log::new(7, 13))], 13),
        cannot(Rule::Sequence),
    );
    let mut files = listed(&named, &[(9, &Log::new(7, 13))], 13);
    files.remove(&3);
    c.add(
        "a list of six runs whose oldest run is missing",
        files,
        cannot(Rule::Missing),
    );
}

pub(crate) fn lists(c: &mut Cases) {
    stores(c);
    longest(c);
    deletes(c);
    filters(c);
    orders(c);
    manifests(c);
    reserved(c);
    small_pages(c);
}
