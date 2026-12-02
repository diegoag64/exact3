//! The written room's bounds on the five loops, counted (LLP 1172.026.004.002.003 §4).
use crate::fill::{offer, run, Commit, Loop, AHEAD, COMMITS, FILL, LOOPS};
use exact_store_file_host::{FillSeed, NativeDirectory};
use exact_store_web::Options;

fn directory() -> NativeDirectory {
    NativeDirectory::new(1, Options::default())
}

/// A loop's counts: commits in written room, fill barriers and bytes, replies that waited
/// behind a fill, bytes written and log bytes appended, barriers, and log replacements.
#[derive(Debug, Default)]
pub(crate) struct Counts {
    inside: usize,
    fills: u64,
    fill_bytes: u64,
    waited: u64,
    written: u64,
    appended: u64,
    barriers: u64,
    files: u64,
    /// Each log file's appended end, the most it came to hold, summed over the files.
    held: u64,
    /// The live log's largest length after a batch, and its length after the last.
    extent: u64,
    last: u64,
}

fn count(commits: &[Commit]) -> Counts {
    let mut c = Counts::default();
    let mut file = u32::MAX;
    let mut ends = std::collections::BTreeMap::new();
    for x in commits {
        for (f, end) in [(x.file, x.after), x.end] {
            let e = ends.entry(f).or_insert(0);
            *e = end.max(*e);
        }
        c.inside += usize::from(x.after <= x.filled);
        c.fills += x.fill_barriers;
        c.fill_bytes += x.fill_bytes;
        c.waited += u64::from(x.fills_waited > 0);
        c.written += x.written;
        c.appended += x.after - x.before;
        c.barriers += x.barriers;
        c.files += u64::from(x.file != file);
        file = x.file;
    }
    c.held = ends.values().sum();
    c.extent = commits.iter().map(|x| x.extent).max().unwrap_or(0);
    c.last = commits.last().map_or(0, |x| x.extent);
    c.files = c.files.max(ends.len() as u64);
    c
}

fn line(l: Loop, paced: bool, what: &str, c: &Counts) -> String {
    let n = u64::from(COMMITS);
    format!(
        "{:<20} {:<6} {:<5} in room {:>3}/{n}  fills {:>4} ({:>9} B)  waited {:>3}  written/batch {:>9}  appended/batch {:>8}  barriers/batch {:.2}  logs {}  extent {} last {}",
        l.name,
        if paced { "paced" } else { "closed" },
        what,
        c.inside,
        c.fills,
        c.fill_bytes,
        c.waited,
        c.written / n,
        c.appended / n,
        c.barriers as f64 / n as f64,
        c.files,
        c.extent,
        c.last,
    )
}

/// Prints the counts with and without fills for each closed and paced loop.
#[test]
#[ignore]
fn fill_reading() {
    let only = std::env::var("FILL_LOOP").ok();
    for l in LOOPS {
        if only.as_deref().is_some_and(|o| !l.name.contains(o)) {
            continue;
        }
        for paced in [false, true] {
            let off = run(&directory(), l, paced, FillSeed::Off);
            let c = count(&off);
            println!("{}", line(l, paced, "off", &c));
            let on = run(&directory(), l, paced, FillSeed::None);
            println!("{}", line(l, paced, "rule", &count(&on)));
        }
    }
}

/// The first small commit enables fills before these loops begin. Each small loop
/// keeps at least the pinned number of commits in room. Fill barriers and bytes are
/// bounded by what each file came to hold plus three chunks per file. Every strict
/// call has one barrier even when the worker filled the room before it.
fn judge(l: Loop, paced: bool, commits: &[Commit]) -> Result<Counts, String> {
    let c = count(commits);
    let n = commits.len();
    let enabled = cfg!(any(target_os = "linux", target_os = "android"));
    let floor = if l.mixed || !enabled {
        0
    } else if paced || l.width <= 10 {
        300
    } else {
        299
    };
    let mut errors = Vec::new();
    if (l.mixed || !enabled) && (c.fills != 0 || c.fill_bytes != 0) {
        errors.push(format!(
            "large strict groups made {} fills ({} B)",
            c.fills, c.fill_bytes
        ));
    }
    if c.inside < floor {
        errors.push(format!(
            "{} of {n} strict commits wrote only into written room, under {floor}",
            c.inside
        ));
    }
    if let Some((i, x)) = (commits.iter().enumerate()).find(|(_, x)| x.commit_barriers != 1) {
        errors.push(format!(
            "commit {i} made {} barriers in its call: its reply waited behind a fill",
            x.commit_barriers
        ));
    }
    let most = commits
        .iter()
        .filter(|x| x.fills_waited > 0)
        .map(|x| x.waited)
        .max();
    if most.is_some_and(|w| w > 6) {
        errors.push(format!(
            "a reply waited {most:?} calls with a fill among them"
        ));
    }
    if (paced && c.waited > 0) || c.waited > c.fills {
        errors.push(format!(
            "{} replies waited behind {} fills",
            c.waited, c.fills
        ));
    }
    let calls = c.held.div_ceil(FILL) + (1 + AHEAD / FILL) * c.files;
    if c.fills > calls {
        errors.push(format!(
            "{} fill calls for {} B held in {} logs, over {calls}",
            c.fills, c.held, c.files
        ));
    }
    let bytes = c.held + (FILL + AHEAD) * c.files;
    if c.fill_bytes > bytes {
        errors.push(format!(
            "{} B of fills for {} B held in {} logs, over {bytes}",
            c.fill_bytes, c.held, c.files
        ));
    }
    if errors.is_empty() {
        Ok(c)
    } else {
        Err(format!(
            "{} ({}): {}",
            l.name,
            if paced { "paced" } else { "closed" },
            errors.join("; ")
        ))
    }
}

#[test]
fn the_log_keeps_written_room_ahead_on_five_loops() {
    let mut failures = Vec::new();
    for l in LOOPS {
        for paced in [false, true] {
            match judge(l, paced, &run(&directory(), l, paced, FillSeed::None)) {
                Ok(c) => println!("{}", line(l, paced, "rule", &c)),
                Err(e) => failures.push(e),
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn seeded_fills_are_refused() {
    if !cfg!(any(target_os = "linux", target_os = "android")) {
        return;
    }
    let [one, _, small, ..] = LOOPS;
    for (seed, l, refusal) in [
        (FillSeed::Off, one, "wrote only into written room"),
        (FillSeed::InCommit, one, "barriers in its call"),
        (FillSeed::Refill, small, "B of fills"),
    ] {
        let e = judge(l, false, &run(&directory(), l, false, seed)).unwrap_err();
        assert!(
            e.contains(refusal),
            "{seed:?} was refused for another reason: {e}"
        );
        println!("{seed:?} refused: {e}");
    }
}

#[test]
fn mixed_loops_keep_the_unfilled_counts() {
    let l = LOOPS[4];
    for paced in [false, true] {
        let base = count(&run(&directory(), l, paced, FillSeed::Off));
        let actual = count(&run(&directory(), l, paced, FillSeed::None));
        println!("{}", line(l, paced, "off", &base));
        println!("{}", line(l, paced, "rule", &actual));
        println!(
            "unfilled totals: {} barriers and {} B",
            base.barriers, base.written
        );
        assert_eq!(
            (
                actual.fills,
                actual.fill_bytes,
                actual.barriers,
                actual.written
            ),
            (0, 0, base.barriers, base.written),
            "large strict groups must keep unfilled barriers and bytes (paced={paced})"
        );
    }
}

/// A burst of one-row strict commits served back to back lands in written room after its
/// first few, in a new store and in a later session of a small one: the fill needs the
/// session's sweep, and the sweep is owed work, so the worker's slice runs after eight light
/// requests in a row even where the store owes nothing else. Only where production fills:
/// this file's `AHEAD` is the room on those platforms.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn a_burst_of_small_commits_gets_its_fill() {
    use exact_store_api::{Batch, Durability, Operation, Store, StoreDirectory};
    let row = |n: u32| Batch::new([Operation::Put(n.to_be_bytes().to_vec(), vec![7; 300])]);
    for later in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("store");
        let host = directory();
        let (mut h, _) = host.open_next(&path).unwrap();
        if later {
            for n in 0..10 {
                h.commit(&row(1_000_000 + n).unwrap(), Durability::Strict)
                    .unwrap();
                while h.maintain().unwrap() {}
            }
            host.close(h).unwrap();
            h = host.open_next(&path).unwrap().0;
        }
        let past = (0..200)
            .filter(|&n| {
                let c = offer(&mut h, &row(n).unwrap());
                c.after > c.filled
            })
            .count();
        println!("later session {later}: {past} of 200 commits past the written room");
        assert!(
            past <= 32,
            "later session {later}: {past} of 200 commits past the room"
        );
    }
}
