//! Joined reads of values apart (LLP 1172.026.004.002.002 §2.5, V5): a range window's gap
//! charge at its edge and over a full window, a window of one value read without advice, a
//! refused or short joined read in a range and in a gather, and a gather's runs read into its
//! answer. Each with the seed it refuses; a gather's memory is `tests/joined_memory.rs`.
use super::*;
use exact_store_api::{Bound, Operation, Range};
use exact_store_web::native::runs::Seed;
use std::os::unix::fs::FileExt;

fn host(seed: Seed) -> NativeDirectory {
    let options = Options {
        freeze_bytes: 1,
        ..Options::default()
    };
    NativeDirectory::new(7, options).with_seed(seed)
}

fn all() -> Range<'static> {
    Range {
        lo: Bound::Unbounded,
        hi: Bound::Unbounded,
        limit: usize::MAX,
        reverse: false,
    }
}

fn value_path(h: &Handle, n: u32) -> std::path::PathBuf {
    let Disk::Two(v) = &h.disk else {
        unreachable!("a native handle")
    };
    let path = v.borrow().files[&n].path.clone();
    path
}

/// The lengths of the value reads since `record_reads`, in order, and the bytes advised.
fn value_reads(h: &Handle) -> (Vec<u64>, u64) {
    let files: Vec<u32> = h.value_files().iter().map(|f| f.0).collect();
    let trace = h.take_reads();
    let reads = (trace.extents.iter())
        .filter(|&&(advice, n, at, _)| !advice && files.contains(&n) && at >= UNIT as u64)
        .map(|e| e.3)
        .collect();
    (reads, trace.advice.iter().map(|a| a.1).sum())
}

/// 32 keys flushed in order, the even ones `gap` bytes long and then deleted, the odd ones
/// 1 KiB: a range's first window, of 16 KiB or, for a range of `limit` at most 64 rows,
/// 64 KiB, holds the 16 live values, 16 KiB of them. The value bytes a whole range reads,
/// and a range whose visitor stops at its first row.
fn gap_reads(gap: usize, limit: usize, seed: Seed) -> (u64, u64) {
    let root = tempfile::tempdir().unwrap();
    let mut h = host(seed).create(root.path(), 11, 1).unwrap();
    let puts = (0..32u8).map(|k| Operation::Put(vec![k], vec![k; [gap, 1024][usize::from(k % 2)]]));
    h.commit(&Batch::new(puts).unwrap(), Durability::Strict)
        .unwrap();
    while h.maintain().unwrap() {}
    let deletes = (0..32u8).step_by(2).map(|k| Operation::Delete(vec![k]));
    h.commit(&Batch::new(deletes).unwrap(), Durability::Strict)
        .unwrap();
    h.record_reads();
    let mut keys = Vec::new();
    h.range(Range { limit, ..all() }, &mut |k, v| {
        assert_eq!(v, [k[0]; 1024]);
        keys.push(k[0]);
        true
    })
    .unwrap();
    assert_eq!(keys, (1..32u8).step_by(2).collect::<Vec<_>>());
    let whole = value_reads(&h).0.iter().sum();
    h.record_reads();
    h.range(Range { limit, ..all() }, &mut |k, _| {
        assert_eq!(k, [1]);
        false
    })
    .unwrap();
    (whole, value_reads(&h).0.iter().sum())
}

#[test]
fn a_window_charges_the_gaps_it_reads_up_to_its_edge() {
    let long = usize::MAX;
    // The window's 16 KiB of values leave 4 KiB of its 20 KiB: one gap of at most 4 KiB.
    assert_eq!(
        gap_reads(4095, long, Seed::None),
        (16384 + 4095, 2048 + 4095)
    );
    assert_eq!(gap_reads(4096, long, Seed::None), (20480, 6144));
    assert_eq!(gap_reads(4097, long, Seed::None), (16384, 1024));
    // A window of 64 KiB leaves 64 KiB for gaps: fifteen of 4 KiB, and none longer.
    assert_eq!(
        gap_reads(4096, 16, Seed::None),
        (16384 + 15 * 4096, 16384 + 15 * 4096)
    );
    assert_eq!(gap_reads(4097, 16, Seed::None), (16384, 1024));
    // The seed: gaps uncharged, the window reads all fifteen.
    assert_eq!(
        gap_reads(4096, long, Seed::GapsUncharged).0,
        16384 + 15 * 4096
    );
}

/// A range's seventh window, its first of 1 MiB and 1,024 rows of 1 KiB: 256 values with a
/// dead 4 KiB value after each, then 768 that lie end to end. The value bytes it reads.
fn full_window_reads(seed: Seed) -> u64 {
    // At 1 KiB a value, the first six windows hold 1,008 rows.
    const FIRST: u16 = 1008;
    const END: u16 = FIRST + 1024;
    let root = tempfile::tempdir().unwrap();
    let mut h = host(seed).create(root.path(), 11, 1).unwrap();
    let put = |k: u16| Operation::Put((2 * k).to_be_bytes().into(), vec![k as u8; 1024]);
    let dead = |k: u16| Operation::Put((2 * k + 1).to_be_bytes().into(), vec![9; 4096]);
    let spaced = (FIRST..END).step_by(4);
    for ops in [
        (0..FIRST).map(put).collect::<Vec<_>>(),
        spaced.clone().flat_map(|k| [put(k), dead(k)]).collect(),
        (FIRST..END)
            .filter(|k| (k - FIRST) % 4 != 0)
            .map(put)
            .collect(),
    ] {
        h.commit(&Batch::new(ops).unwrap(), Durability::Strict)
            .unwrap();
        while h.maintain().unwrap() {}
    }
    let deletes = spaced.map(|k| Operation::Delete((2 * k + 1).to_be_bytes().into()));
    h.commit(&Batch::new(deletes).unwrap(), Durability::Strict)
        .unwrap();
    h.record_reads();
    let mut k = 0u16;
    h.range(all(), &mut |key, v| {
        assert_eq!((key, v), (&(2 * k).to_be_bytes()[..], &[k as u8; 1024][..]));
        if k == FIRST - 1 {
            h.record_reads();
        }
        k += 1;
        true
    })
    .unwrap();
    assert_eq!(k, END);
    value_reads(&h).0.iter().sum()
}

#[test]
fn a_full_window_reads_at_most_a_quarter_more_than_its_bytes() {
    assert_eq!(full_window_reads(Seed::None), 1_310_720);
    // The seed: gaps uncharged, the window read 2,093,056 bytes.
    assert!(full_window_reads(Seed::GapsUncharged) > 1_310_720);
}

#[test]
fn a_window_of_one_value_reads_it_without_advice() {
    for seed in [Seed::None, Seed::AdvisesLoneValue] {
        let root = tempfile::tempdir().unwrap();
        let mut h = host(seed).create(root.path(), 11, 1).unwrap();
        // The first window, of 16 KiB, closes before the second value, and the second, of
        // 32 KiB, with it: each is alone. The third holds the last two.
        let puts = [(0, 8192), (1, 32768), (2, 1024), (3, 1024)];
        let puts = puts.map(|(k, n)| Operation::Put(vec![k], vec![k; n]));
        h.commit(&Batch::new(puts).unwrap(), Durability::Strict)
            .unwrap();
        while h.maintain().unwrap() {}
        h.record_reads();
        let mut keys = Vec::new();
        h.range(all(), &mut |k, _| {
            keys.push(k[0]);
            true
        })
        .unwrap();
        assert_eq!(keys, [0, 1, 2, 3]);
        let (reads, advised) = value_reads(&h);
        assert_eq!(reads, [8192, 32768, 2048]);
        // The window of the last two is advised; the seed advises the lone ones too.
        let lone = u64::from(seed == Seed::AdvisesLoneValue) * (8192 + 32768);
        assert_eq!(advised, 2048 + lone, "{seed:?}");
    }
}

/// 48 values of 1 KiB end to end; a range's first window joins 16 of them in one read.
fn forty_eight(seed: Seed) -> (tempfile::TempDir, Handle, std::path::PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let mut h = host(seed).create(root.path(), 11, 1).unwrap();
    let puts = (0..48u8).map(|k| Operation::Put(vec![k], vec![k; 1024]));
    h.commit(&Batch::new(puts).unwrap(), Durability::Strict)
        .unwrap();
    while h.maintain().unwrap() {}
    h.get(&[0]).unwrap().unwrap();
    let path = value_path(&h, h.value_files()[0].0);
    (root, h, path)
}

fn refuse_next_read(h: &Handle, path: std::path::PathBuf) {
    refuse_next_read_as(h, path, std::io::ErrorKind::Other);
}

/// The next read of `path` fails as `kind`.
fn refuse_next_read_as(h: &Handle, path: std::path::PathBuf, kind: std::io::ErrorKind) {
    let Disk::Two(v) = &h.disk else {
        unreachable!("a native handle")
    };
    v.borrow().names.inject(move |op| {
        let read = matches!(op, exact_store_faults::NativeOp::Read(p) if *p == path);
        read.then_some(kind)
    });
}

#[test]
fn a_denied_joined_read_is_answered_as_a_denial_and_the_next_read_succeeds() {
    let (_root, h, path) = forty_eight(Seed::None);
    refuse_next_read_as(&h, path.clone(), std::io::ErrorKind::PermissionDenied);
    let mut visits = 0;
    let reply = h.range(all(), &mut |_, _| {
        visits += 1;
        true
    });
    assert!(matches!(reply, Err(Refusal::AccessDenied(_))), "{reply:?}");
    assert_eq!(visits, 0);
    h.range(all(), &mut |_, _| {
        visits += 1;
        true
    })
    .unwrap();
    assert_eq!(visits, 48);
    refuse_next_read_as(&h, path, std::io::ErrorKind::PermissionDenied);
    let reply = h.get_many(&[&[0], &[1]]);
    assert!(matches!(reply, Err(Refusal::AccessDenied(_))), "{reply:?}");
    assert_eq!(h.get_many(&[&[0], &[1]]).unwrap().len(), 2);
}

#[test]
fn a_refused_joined_read_is_answered_before_any_visit() {
    // An injected end of file is a failure of the host, not a file read short.
    let (_root, h, path) = forty_eight(Seed::None);
    refuse_next_read_as(&h, path, std::io::ErrorKind::UnexpectedEof);
    let mut visits = 0;
    let reply = h.range(all(), &mut |_, _| {
        visits += 1;
        true
    });
    assert!(matches!(reply, Err(Refusal::HostFailure(_))), "{reply:?}");
    assert_eq!(visits, 0);
    let (_root, h, path) = forty_eight(Seed::None);
    refuse_next_read_as(&h, path, std::io::ErrorKind::UnexpectedEof);
    h.record_reads();
    let reply = h.get_many(&[&[0], &[1]]);
    assert!(matches!(reply, Err(Refusal::HostFailure(_))), "{reply:?}");
    assert_eq!(value_reads(&h).0, [2048]);
    for seed in [Seed::None, Seed::RetriesRefused] {
        let (_root, mut h, path) = forty_eight(seed);
        refuse_next_read(&h, path.clone());
        h.record_reads();
        let mut visits = 0;
        let reply = h.range(all(), &mut |_, _| {
            visits += 1;
            true
        });
        let reads = value_reads(&h).0;
        if seed == Seed::None {
            assert!(matches!(reply, Err(Refusal::HostFailure(_))), "{reply:?}");
            assert_eq!((visits, reads), (0, vec![16384]));
        } else {
            // The seed reads the window's values alone and visits them before answering.
            assert!(visits > 0, "{seed:?}");
        }
        let (_root, mut h, path) = forty_eight(seed);
        refuse_next_read(&h, path);
        let keys: Vec<[u8; 1]> = (0..48).map(|k| [k]).collect();
        let keys: Vec<&[u8]> = keys.iter().map(|k| k.as_slice()).collect();
        h.record_reads();
        let reply = h.get_many(&keys);
        let reads = value_reads(&h).0;
        if seed == Seed::None {
            assert!(matches!(reply, Err(Refusal::HostFailure(_))), "{reply:?}");
            // One attempt, and nothing read alone after it.
            assert_eq!(reads, [48 * 1024]);
        } else {
            assert_eq!(reads.len(), 49, "{seed:?}");
        }
    }
}

#[test]
fn a_short_joined_read_reads_its_values_alone() {
    for seed in [Seed::None, Seed::TrustsShort] {
        // The value file ends inside the second value.
        let (_root, mut h, path) = forty_eight(seed);
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(UNIT as u64 + 1536).unwrap();
        h.record_reads();
        let mut keys = Vec::new();
        let reply = h.range(all(), &mut |k, v| {
            assert_eq!(v, [k[0]; 1024]);
            keys.push(k[0]);
            true
        });
        let refused = matches!(&reply, Err(Refusal::CannotRecover(m)) if m.contains("missing"));
        let reads = value_reads(&h).0;
        if seed == Seed::None {
            // The healthy first row is delivered; the second, read alone, is refused.
            assert!(refused, "{reply:?}");
            assert_eq!((keys, reads), (vec![0], vec![16384, 1024, 1024]));
        } else {
            assert!(!refused, "{seed:?}: {reply:?}");
        }
        let (_root, mut h, path) = forty_eight(seed);
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(UNIT as u64 + 1536).unwrap();
        let asked: Vec<[u8; 1]> = (0..48).map(|k| [k]).collect();
        let asked: Vec<&[u8]> = asked.iter().map(|k| k.as_slice()).collect();
        h.record_reads();
        let reply = h.get_many(&asked);
        let refused = matches!(&reply, Err(Refusal::CannotRecover(m)) if m.contains("missing"));
        let reads = value_reads(&h).0;
        if seed == Seed::None {
            assert!(refused, "{reply:?}");
            assert_eq!(reads, [48 * 1024, 1024, 1024]);
        } else {
            assert!(!refused, "{seed:?}: {reply:?}");
        }
    }
}

#[test]
fn a_gather_reads_each_run_into_its_answer_and_checks_each_value() {
    for seed in [Seed::None, Seed::UncheckedValues] {
        let root = tempfile::tempdir().unwrap();
        let mut h = host(seed).create(root.path(), 11, 1).unwrap();
        // Eight runs of 16 KiB values, interleaved in key order.
        for stripe in 0..8u8 {
            let puts = (stripe..64).step_by(8);
            let puts = puts.map(|k| Operation::Put(vec![k], vec![k; 16 << 10]));
            h.commit(&Batch::new(puts).unwrap(), Durability::Strict)
                .unwrap();
            while h.maintain().unwrap() {}
        }
        let keys: Vec<[u8; 1]> = (0..64).map(|k| [k]).collect();
        let keys: Vec<&[u8]> = keys.iter().map(|k| k.as_slice()).collect();
        h.record_reads();
        let answer = h.get_many(&keys).unwrap();
        for (k, value) in answer.iter().enumerate() {
            assert_eq!(value.as_deref(), Some(&[k as u8; 16 << 10][..]));
        }
        let reads = value_reads(&h).0;
        // The runs lie end to end in their value file: one read in file order fills them all.
        assert_eq!(reads, [1 << 20]);
        // One byte of key 9's value, the second of its run, is changed on disk.
        let value = [9u8; 64];
        for (n, ..) in h.value_files() {
            let path = value_path(&h, n);
            let bytes = std::fs::read(&path).unwrap();
            if let Some(at) = bytes.windows(64).position(|w| w == value) {
                let file = std::fs::OpenOptions::new().write(true).open(&path);
                file.unwrap()
                    .write_all_at(&[0xff], at as u64 + 100)
                    .unwrap();
            }
        }
        let reply = h.get_many(&keys);
        if seed == Seed::None {
            let damaged =
                matches!(&reply, Err(Refusal::CannotRecover(m)) if m.contains("checksum"));
            assert!(damaged, "{reply:?}");
        } else {
            assert!(reply.is_ok(), "{seed:?}");
        }
    }
}

#[test]
fn a_gather_checks_a_value_files_header_at_its_first_read() {
    let root = tempfile::tempdir().unwrap();
    let host = host(Seed::None);
    let mut h = host.create(root.path(), 11, 1).unwrap();
    let puts = (0..8u8).map(|k| Operation::Put(vec![k], vec![k; 1024]));
    h.commit(&Batch::new(puts).unwrap(), Durability::Strict)
        .unwrap();
    while h.maintain().unwrap() {}
    let path = value_path(&h, h.value_files()[0].0);
    host.close(h).unwrap();
    // The header's store identity is changed: the values' own bytes are intact.
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.write_all_at(&[0x5a], 40).unwrap();
    let h = host.open(root.path(), 1).unwrap();
    let keys: Vec<[u8; 1]> = (0..8).map(|k| [k]).collect();
    let keys: Vec<&[u8]> = keys.iter().map(|k| k.as_slice()).collect();
    let reply = h.get_many(&keys);
    let refused = matches!(&reply, Err(Refusal::CannotRecover(m)) if m.contains("header"));
    assert!(refused, "{reply:?}");
}

/// 8,192 rows with keys of `len` bytes, every 8th value 1 KiB apart and the rest 8 bytes
/// inline. The value reads of a range: a window's values apart lie end to end.
fn reads_with_long_keys(len: usize, seed: Seed) -> Vec<u64> {
    let root = tempfile::tempdir().unwrap();
    let mut h = host(seed).create(root.path(), 11, 1).unwrap();
    let key = |n: u16| {
        let mut key = vec![7; len];
        key[..2].copy_from_slice(&n.to_be_bytes());
        key
    };
    let value = |n: u16| vec![n as u8; if n % 8 == 0 { 1024 } else { 8 }];
    for rows in (0..8192u16).collect::<Vec<_>>().chunks(512) {
        let puts = rows.iter().map(|&n| Operation::Put(key(n), value(n)));
        h.commit(&Batch::new(puts).unwrap(), Durability::Strict)
            .unwrap();
        while h.maintain().unwrap() {}
    }
    h.record_reads();
    let mut n = 0u16;
    h.range(all(), &mut |k, v| {
        assert_eq!((k, v), (&key(n)[..], &value(n)[..]));
        n += 1;
        true
    })
    .unwrap();
    assert_eq!(n, 8192);
    value_reads(&h).0
}

#[test]
fn a_window_holds_at_most_its_bytes_of_keys() {
    // A window of 1 MiB closes at 1,024 rows of 1 KiB keys: 128 values apart.
    let max = |reads: Vec<u64>| reads.into_iter().max().unwrap();
    assert_eq!(max(reads_with_long_keys(1024, Seed::None)), 128 << 10);
    // The seed: keys unbounded, the window of 4,096 rows holds 4 MiB of keys.
    assert_eq!(
        max(reads_with_long_keys(1024, Seed::UnboundedKeys)),
        512 << 10
    );
    // Keys of 1,000 bytes do not land on the window's bytes: a full window admits 1,048 rows,
    // and closes before the key that would pass them, so each full window's values apart are
    // 131 or 132 and a window that admitted that key would hold one more.
    let reads = reads_with_long_keys(1000, Seed::None);
    let full: Vec<u64> = reads.iter().copied().filter(|&r| r >= 130 << 10).collect();
    assert!(
        !full.is_empty() && full.iter().all(|&r| r <= 131 << 10),
        "{reads:?}"
    );
}

/// Sixteen values of 1 KiB in four runs, each run's four (keys 4 apart) end to end and
/// 8 KiB from the next run's: a range of 16 or a gather of them reads four extents.
fn four_runs(seed: Seed) -> (tempfile::TempDir, Handle) {
    let root = tempfile::tempdir().unwrap();
    let mut h = host(seed).create(root.path(), 11, 1).unwrap();
    for run in 0..4u8 {
        let puts = (run..16)
            .step_by(4)
            .map(|k| Operation::Put(vec![k], vec![k; 1024]));
        let pad = Operation::Put(vec![100 + run], vec![0; 8192]);
        let puts = puts.chain([pad]);
        h.commit(&Batch::new(puts).unwrap(), Durability::Strict)
            .unwrap();
        while h.maintain().unwrap() {}
    }
    (root, h)
}

#[test]
fn a_gather_answers_a_refused_run_at_once_and_a_lone_short_value_as_a_get() {
    // Four runs of four values: a gather reads the first run and is refused there.
    let (_root, h) = four_runs(Seed::None);
    let path = value_path(&h, h.value_files()[0].0);
    let keys: Vec<[u8; 1]> = (0..16).map(|k| [k]).collect();
    let keys: Vec<&[u8]> = keys.iter().map(|k| k.as_slice()).collect();
    h.get_many(&keys).unwrap();
    refuse_next_read(&h, path);
    h.record_reads();
    let reply = h.get_many(&keys);
    assert!(matches!(reply, Err(Refusal::HostFailure(_))), "{reply:?}");
    assert_eq!(value_reads(&h).0, [4096]);
    // A value alone whose file ends inside it: one read, refused as a get refuses it.
    let (_root, h, path) = forty_eight(Seed::None);
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(UNIT as u64 + 4 * 1024 + 10).unwrap();
    h.record_reads();
    let reply = h.get_many(&[&[4]]);
    let missing = matches!(&reply, Err(Refusal::CannotRecover(m)) if m.contains("missing"));
    assert!(missing, "{reply:?}");
    assert_eq!(value_reads(&h).0, [1024]);
    assert_eq!(h.get(&[4]).map(|_| ()), reply.map(|_| ()));
}

#[test]
fn a_gather_answers_the_first_failing_value_in_request_order() {
    for seed in [Seed::None, Seed::WindowOrder] {
        let root = tempfile::tempdir().unwrap();
        let mut h = host(seed).create(root.path(), 11, 1).unwrap();
        // Keys 1 and 2 in one published run, 9 and 10 in a newer one: one window finds
        // the newer run's values first.
        for keys in [[1u8, 2], [9, 10]] {
            let puts = keys.map(|k| Operation::Put(vec![k], vec![k; 1024]));
            h.commit(&Batch::new(puts).unwrap(), Durability::Strict)
                .unwrap();
            let commit = |h: &Handle| {
                let Disk::Two(v) = &h.disk else {
                    unreachable!("a native handle")
                };
                let commit = v.borrow().layout.commit;
                commit
            };
            let before = commit(&h);
            while commit(&h) == before && h.maintain().unwrap() {}
        }
        // Key 1's value is damaged and key 10's file ends inside its value.
        let place = |k: u8| {
            h.record_reads();
            h.get(&[k]).unwrap();
            let files = h.value_files();
            let e = (h.take_reads().extents.into_iter())
                .find(|e| !e.0 && e.2 >= UNIT as u64 && files.iter().any(|f| f.0 == e.1))
                .unwrap();
            let path = value_path(&h, e.1);
            let file = std::fs::OpenOptions::new().write(true).open(path);
            (file.unwrap(), e.2)
        };
        let (one, at) = place(1);
        let (ten, end) = place(10);
        one.write_all_at(&[99], at).unwrap();
        ten.set_len(end + 10).unwrap();
        let first = h.get(&[1]).unwrap_err();
        assert_ne!(first, h.get(&[10]).unwrap_err());
        let gather = h.get_many(&[&[1], &[2], &[9], &[10]]).unwrap_err();
        // The seed answers key 10's missing bytes, found first.
        assert_eq!(gather == first, seed == Seed::None, "{gather:?}");
    }
}

#[test]
fn a_gather_answers_a_lone_short_value_at_its_turn_among_the_requests() {
    for seed in [Seed::None, Seed::ShortAtOnce] {
        // Keys 0 and 4 are two values alone, as a gather of them reads them: key 0's is
        // damaged, and the file ends inside key 4's.
        let (_root, h, path) = forty_eight(seed);
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.write_all_at(&[99], UNIT as u64).unwrap();
        file.set_len(UNIT as u64 + 4 * 1024 + 10).unwrap();
        let first = h.get(&[0]).unwrap_err();
        assert_ne!(first, h.get(&[4]).unwrap_err());
        h.record_reads();
        let gather = h.get_many(&[&[0], &[4]]).unwrap_err();
        // Each value read once; the seed answers key 4's missing bytes at its read.
        assert_eq!(value_reads(&h).0, [1024, 1024]);
        assert_eq!(gather == first, seed == Seed::None, "{gather:?}");
        // Asked in the other order, key 4's answers: request order, not key or file order.
        if seed == Seed::None {
            let reversed = h.get_many(&[&[4], &[0]]).unwrap_err();
            assert_eq!(reversed, h.get(&[4]).unwrap_err());
        }
    }
}

#[test]
fn a_visitor_that_stops_at_its_first_row_caused_the_first_windows_reads() {
    // A long range: 15 KiB at key 1, a dead 4 KiB value, 1 KiB at key 3, then 64 inline
    // rows. Its first window of 16 KiB joins keys 1 and 3 across the gap: 20 KiB.
    let root = tempfile::tempdir().unwrap();
    let mut h = host(Seed::None).create(root.path(), 11, 1).unwrap();
    let rows = [(1u8, 15 << 10), (2, 4096), (3, 1024)];
    let rows = rows.into_iter().chain((4..68).map(|k| (k, 1)));
    let puts = rows.map(|(k, n)| Operation::Put(vec![k], vec![k; n]));
    h.commit(&Batch::new(puts).unwrap(), Durability::Strict)
        .unwrap();
    while h.maintain().unwrap() {}
    h.commit(
        &Batch::new([Operation::Delete(vec![2])]).unwrap(),
        Durability::Strict,
    )
    .unwrap();
    h.record_reads();
    h.get(&[3]).unwrap();
    let files = h.value_files();
    let three = (h.take_reads().extents.into_iter())
        .find(|e| !e.0 && e.2 >= UNIT as u64 && files.iter().any(|f| f.0 == e.1))
        .unwrap();
    let first_row = |h: &Handle| {
        h.record_reads();
        let mut keys = vec![];
        let reply = h.range(all(), &mut |k, v| {
            assert_eq!(v, vec![k[0]; 15 << 10]);
            keys.push(k[0]);
            false
        });
        assert_eq!((reply, keys), (Ok(()), vec![1]));
        value_reads(h).0
    };
    assert_eq!(first_row(&h), [20 << 10]);
    // The file ends one byte inside key 3's value: the joined read reads short, and the
    // values are read alone up to the row the visitor stops at, key 1's 15 KiB.
    let path = value_path(&h, three.1);
    let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_len(three.2 + three.3 - 1).unwrap();
    assert_eq!(first_row(&h), [20 << 10, 15 << 10]);
}
