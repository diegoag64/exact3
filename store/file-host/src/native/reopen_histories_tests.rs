//! Histories of public calls that freeze after relaxed records, and the stores they leave.
//! A segment frame written inside the group those records opened would let the copy search
//! take, as the group's copy, bytes that are not its copy. Where a walk entered the group at
//! the frame, after the group's origin, those would be never-written zeros or the copy of an
//! earlier segment's part; where the frame's write was lost, they would be its zeros and the
//! later segment's first record. A freeze closes the open group first
//! (`Volume::begin_segment`), so no history leaves either layout. Each history ends in a
//! clean stop (a close or a drop) or in every stop with power lost inside one call. Every
//! store it leaves is opened by the writer and by the independent reader, and each must
//! return one submitted state at or after the last acknowledged commit, from the model of
//! what was submitted; the writer then commits a relaxed row and a strict one and reads
//! both back.
use super::explore_tests::{all_rows, digest, materialize, reader, Image, Tree, PARTITION};
use super::*;
use exact_store_api::{Batch, Durability, Operation, Store, StoreDirectory};
use exact_store_faults::NativeOp;
use exact_store_web::native::parts::Limits;
use std::collections::BTreeMap;

type State = BTreeMap<Vec<u8>, Vec<u8>>;

/// One public call of a history.
#[derive(Clone, Copy, Debug)]
pub(super) enum Call {
    /// A commit of `count` puts of fresh keys, each value `bytes` long.
    Commit(Durability, usize, usize),
    /// A commit of one put of a fresh key for each value size.
    Sizes(Durability, &'static [usize]),
    /// `maintain` called this many times.
    Maintain(usize),
    /// `maintain` called until it answers that no work is owed.
    Rest,
    /// `get` of the first key, this many times: each is a request the worker serves.
    Get(usize),
}

/// How the history ends.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum End {
    /// A close, then an open at the same epoch.
    Close,
    /// The handle dropped without a close, then `open_next`.
    Drop,
    /// Every stop with power lost inside the last call: each image the cut model leaves
    /// before each of its file operations and after the last.
    PowerLost,
}

/// The options the store is made and opened with.
#[derive(Clone, Copy, Debug)]
pub(super) enum Host {
    /// What an app uses: `NativeDirectory::new` with every option at its default.
    App,
    /// A freeze at every `maintain` that finds a record: config 43 of the random driver.
    EveryFreeze,
    /// Small slices, levels and parts over three key families, and a freeze at every
    /// `maintain` that finds a record.
    Set4,
    /// `freeze_bytes: 1` and every other option at its default.
    FreezeOne,
}

fn host(kind: Host) -> NativeDirectory {
    match kind {
        Host::App => NativeDirectory::new(PARTITION, Options::default()),
        Host::EveryFreeze => NativeDirectory::new(
            PARTITION,
            Options {
                freeze_bytes: 1,
                level_bytes: 200 << 10,
                ..Options::default()
            },
        )
        .with_parts(
            Limits {
                cap: 256 << 10,
                floor: 53 << 10,
            },
            8 << 10,
        )
        .with_blocks(96 << 10),
        Host::Set4 => NativeDirectory::new(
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
        .with_families(vec![vec![16], vec![32], vec![48]]),
        Host::FreezeOne => NativeDirectory::new(
            PARTITION,
            Options {
                freeze_bytes: 1,
                ..Options::default()
            },
        ),
    }
}

/// What a history found: one line for each store it left that a decoder refused or read
/// as no submitted state in bounds.
#[derive(Debug, Default)]
pub(super) struct Found {
    pub stores: usize,
    /// Stores a decoder refused or misread.
    pub bad_stores: usize,
    pub refused: Vec<String>,
    /// Each call's answer, in order.
    pub answers: Vec<String>,
    /// Log writes a `maintain` began inside a unit: a segment frame written into a group
    /// that records had opened.
    pub inside: usize,
    /// Slices that froze the live segment in its file while that file held bytes no barrier
    /// had covered: the freezes a frame inside a group could come from.
    pub uncovered: usize,
    /// Barriers on a log file, for each call in order.
    pub log_syncs: Vec<usize>,
    pub trace: Vec<String>,
}

struct Model {
    states: Vec<State>,
    acked: usize,
    next_key: u64,
}

impl Model {
    fn batch(&mut self, sizes: impl Iterator<Item = usize>) -> (Batch, State) {
        let mut state = self.states.last().unwrap().clone();
        let mut operations = Vec::new();
        for bytes in sizes {
            let n = self.next_key;
            self.next_key += 1;
            let key = format!("k{n:07}").into_bytes();
            let mut value = vec![(n % 251) as u8; bytes];
            if let Some(first) = value.first_mut() {
                *first = (n >> 8) as u8;
            }
            state.insert(key.clone(), value.clone());
            operations.push(Operation::Put(key, value));
        }
        (Batch::new(operations).unwrap(), state)
    }

    /// The submitted state the rows are, at or after the last acknowledged one and at most
    /// `hi`.
    fn find(&self, rows: &[(Vec<u8>, Vec<u8>)], hi: usize) -> Option<usize> {
        let rows: State = rows.iter().cloned().collect();
        (self.acked..=hi).rev().find(|&k| self.states[k] == rows)
    }
}

fn trace_writes(events: &[NativeOp], names: &mut BTreeMap<u64, String>, out: &mut Vec<String>) {
    for e in events {
        match e {
            NativeOp::Create(id, path) => {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                names.insert(*id, name);
            }
            NativeOp::Write(id, at, b) => {
                let name = names.get(id).cloned().unwrap_or_else(|| format!("#{id}"));
                let tag = b
                    .get(..8)
                    .filter(|t| t.starts_with(b"Ex"))
                    .map(|t| String::from_utf8_lossy(&t[..7]).into_owned())
                    .unwrap_or_default();
                out.push(format!("  write {name} {at}..{} {tag}", at + b.len()));
            }
            NativeOp::Sync(id) => {
                let name = names.get(id).cloned().unwrap_or_else(|| format!("#{id}"));
                out.push(format!("  sync {name}"));
            }
            _ => {}
        }
    }
}

/// Both decoders over one image; a line for each that refuses or misreads.
fn judge(
    image: &Image,
    kind: Host,
    epoch: Option<u64>,
    model: &Model,
    hi: usize,
    what: &str,
) -> Vec<String> {
    let mut bad = Vec::new();
    match reader(image) {
        Ok((rows, _)) => {
            if model.find(&rows, hi).is_none() {
                bad.push(format!(
                    "{what}: reader read {} rows, no state in {}..={hi}",
                    rows.len(),
                    model.acked
                ));
            }
        }
        Err(e) => bad.push(format!("{what}: reader refused {e}")),
    }
    let root = materialize(image);
    let host = host(kind);
    // A close is followed by an open at its epoch; any other stop by an app's start, which
    // claims the next epoch.
    let open = || match epoch {
        Some(epoch) => host.open(root.path(), epoch),
        None => host.open_next(root.path()).map(|(h, _)| h),
    };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(open)) {
        Ok(Ok(mut h)) => {
            match all_rows(&h) {
                Ok(rows) if model.find(&rows, hi).is_none() => bad.push(format!(
                    "{what}: writer read {} rows, no state in {}..={hi}",
                    rows.len(),
                    model.acked
                )),
                Ok(_) => {}
                Err(e) => bad.push(format!("{what}: writer range refused {e:?}")),
            }
            bad.extend(writes_after_open(&mut h, what));
        }
        Ok(Err(e)) => bad.push(format!("{what}: writer refused {e:?}")),
        Err(_) => bad.push(format!("{what}: writer panicked")),
    }
    bad
}

/// A store a writer opens also takes writes: a relaxed commit, then a strict one, then a
/// read that returns both. An open can accept a store whose next append the writer refuses,
/// so an open alone does not show the store is usable. The keys sort after every key the
/// model writes (`k` then digits). The read is the handle's, so it does not show the rows
/// reached the files; the strict commit's barrier is what the store must take.
fn writes_after_open(h: &mut Handle, what: &str) -> Option<String> {
    let rows = [
        (b"z1".to_vec(), vec![1; 200]),
        (b"z2".to_vec(), vec![2; 9_000]),
    ];
    for ((key, value), durability) in rows.iter().zip([Durability::Relaxed, Durability::Strict]) {
        let batch = Batch::new([Operation::Put(key.clone(), value.clone())]).unwrap();
        if let Err(e) = h.commit(&batch, durability) {
            return Some(format!(
                "{what}: writer's {durability:?} commit after the open refused {e:?}"
            ));
        }
    }
    for (key, value) in &rows {
        match h.get(key) {
            Ok(Some(v)) if v == *value => {}
            other => {
                return Some(format!(
                    "{what}: a row committed after the open reads {other:?}"
                ))
            }
        }
    }
    None
}

/// One maintenance slice. It counts in `found.uncovered` when it freezes the live segment in
/// its file (the segment changes, the file does not) while the live log's durable end lies
/// behind its physical end, read from the handle before the slice; a publication or a
/// replacement alone does not count.
fn slice(h: &mut Handle, found: &mut Found) -> Result<bool, Refusal> {
    let w = h.witnesses();
    let durable = w.logs.iter().find(|l| l.0 == w.live).map_or(0, |l| l.1);
    let open = durable < w.dead_prefix + w.live_span;
    let answer = h.maintain();
    let after = h.witnesses();
    if open && after.segment != w.segment && after.live == w.live {
        found.uncovered += 1;
    }
    answer
}

/// Runs `calls` on a fresh store made with `kind`'s options, ends it with `end`, and
/// judges every store the end leaves.
pub(super) fn run(kind: Host, calls: &[Call], end: End, trace: bool) -> Found {
    let root = tempfile::tempdir().unwrap();
    let base = Tree::take(root.path());
    let host = host(kind);
    let mut found = Found::default();
    let mut model = Model {
        states: vec![State::new()],
        acked: 0,
        next_key: 0,
    };
    let mut h = host.create(root.path(), 11, 1).unwrap();
    let mut names = BTreeMap::new();
    let mut events: Vec<NativeOp> = std::mem::take(&mut *host.events.borrow_mut());
    let mut lines = vec!["create".to_owned()];
    trace_writes(&events, &mut names, &mut lines);
    let (mut last_start, mut last_acked) = (events.len(), 0);
    for (i, call) in calls.iter().enumerate() {
        (last_start, last_acked) = (events.len(), model.acked);
        let answer = match *call {
            Call::Commit(durability, ..) | Call::Sizes(durability, _) => {
                let (batch, state) = match *call {
                    Call::Sizes(_, sizes) => model.batch(sizes.iter().copied()),
                    Call::Commit(_, count, bytes) => model.batch(std::iter::repeat_n(bytes, count)),
                    _ => unreachable!(),
                };
                let answer = h.commit(&batch, durability);
                if answer.is_ok() {
                    model.states.push(state);
                    if durability == Durability::Strict {
                        model.acked = model.states.len() - 1;
                    }
                }
                format!("{answer:?}")
            }
            Call::Maintain(n) => {
                let answers: Vec<_> = (0..n).map(|_| slice(&mut h, &mut found)).collect();
                format!("{answers:?}")
            }
            Call::Get(n) => {
                let answers: Vec<_> = (0..n)
                    .map(|_| h.get(b"k0000000").map(|v| v.is_some()))
                    .collect();
                format!("{answers:?}")
            }
            Call::Rest => {
                let mut n = 0;
                while slice(&mut h, &mut found) == Ok(true) && n < 10_000 {
                    n += 1;
                }
                format!("{} slices", n + 1)
            }
        };
        found.answers.push(answer.clone());
        let new = std::mem::take(&mut *host.events.borrow_mut());
        lines.push(format!("call {i} {call:?}: {answer}"));
        trace_writes(&new, &mut names, &mut lines);
        let maintains = matches!(call, Call::Maintain(_) | Call::Rest);
        let log = |id: &u64| names.get(id).is_some_and(|n| n.starts_with('l'));
        let syncs = new
            .iter()
            .filter(|e| matches!(e, NativeOp::Sync(id) if log(id)))
            .count();
        found.log_syncs.push(syncs);
        if maintains {
            found.inside += new
                .iter()
                .filter(|e| match e {
                    NativeOp::Write(id, at, _) => {
                        names.get(id).is_some_and(|n| n.starts_with('l')) && at % UNIT != 0
                    }
                    _ => false,
                })
                .count();
        }
        events.extend(new);
    }
    if trace {
        found.trace = lines;
    }
    let hi = model.states.len() - 1;
    match end {
        End::Close | End::Drop => {
            let epoch = match end {
                End::Close => {
                    host.close(h).unwrap();
                    Some(1)
                }
                _ => {
                    drop(h);
                    None
                }
            };
            model.acked = match end {
                End::Close => hi,
                _ => model.acked,
            };
            let image = Tree::take(root.path()).image();
            if let Some(dir) = std::env::var_os("REOPEN_KEEP") {
                keep(&image, std::path::Path::new(&dir));
            }
            found.stores = 1;
            found.refused = judge(&image, kind, epoch, &model, hi, &format!("{end:?}"));
            found.bad_stores = usize::from(!found.refused.is_empty());
        }
        End::PowerLost => {
            drop(h);
            // No call inside which the power is lost was acknowledged.
            model.acked = last_acked;
            let mut seen = std::collections::BTreeSet::new();
            // `REOPEN_SAMPLE`: judge one distinct image in this many, by digest.
            let sample = std::env::var("REOPEN_SAMPLE").map_or(1, |v| v.parse().unwrap());
            let mut m = base.model();
            for e in &events[..last_start] {
                m.step(e);
            }
            for g in last_start..=events.len() {
                if g > last_start {
                    m.step(&events[g - 1]);
                }
                let what = format!(
                    "stop before operation {} of {}",
                    g - last_start,
                    events.len() - last_start
                );
                // Each image is judged as the cut model yields it, so no stop holds more
                // than one image of the store in memory.
                m.images(root.path(), |image| {
                    let d = digest(&image);
                    if !seen.insert(d) || d % sample != 0 {
                        return;
                    }
                    found.stores += 1;
                    let bad = judge(&image, kind, None, &model, hi, &what);
                    if let (false, Some(dir)) = (bad.is_empty(), std::env::var_os("REOPEN_DUMP")) {
                        let at = std::path::Path::new(&dir).join(found.bad_stores.to_string());
                        keep(&image, &at);
                        fs::write(at.join("why"), bad.join("\n")).unwrap();
                    }
                    found.bad_stores += usize::from(!bad.is_empty());
                    found.refused.extend(bad);
                });
            }
        }
    }
    found
}

/// Writes `image`'s files under `at`.
fn keep(image: &Image, at: &std::path::Path) {
    for (name, b) in image.iter().filter(|(n, _)| !n.ends_with('/')) {
        fs::create_dir_all(at.join(name).parent().unwrap()).unwrap();
        fs::write(at.join(name), b).unwrap();
    }
}

/// Opens a copy of the store in `REOPEN_IMAGE` with `REOPEN_HOST`'s options: the reader,
/// then the writer at epoch 1 and through `open_next`, each on its own copy; prints what
/// each answers and whether the writer's open changed a byte of its copy.
#[test]
#[ignore = "an instrument: one kept image named in the environment"]
fn reopen_image_from_the_environment() {
    let dir = std::env::var("REOPEN_IMAGE").unwrap();
    let kind = match std::env::var("REOPEN_HOST").as_deref() {
        Ok("every") => Host::EveryFreeze,
        Ok("set4") => Host::Set4,
        Ok("one") => Host::FreezeOne,
        _ => Host::App,
    };
    let image = Tree::take(std::path::Path::new(&dir)).image();
    match reader(&image) {
        Ok((rows, last)) => println!("reader: {} rows, last commit {last}", rows.len()),
        Err(e) => println!("reader: refused {e}"),
    }
    for next in [false, true] {
        let root = materialize(&image);
        let host = host(kind);
        let opened = match next {
            false => host.open(root.path(), 1),
            true => host.open_next(root.path()).map(|(h, _)| h),
        };
        let what = match opened {
            Ok(h) => match all_rows(&h) {
                Ok(rows) => format!("{} rows", rows.len()),
                Err(e) => format!("range refused {e:?}"),
            },
            Err(e) => format!("refused {e:?}"),
        };
        let left = Tree::take(root.path()).image();
        let changed = left != image;
        let how = if next { "open_next" } else { "open at epoch 1" };
        println!("writer {how}: {what}; the copy changed on disk: {changed}");
    }
}

fn parse(spec: &str) -> Vec<Call> {
    spec.split_whitespace()
        .map(|t| {
            let (head, rest) = t.split_at(1);
            let (bytes, count) = rest
                .split_once('x')
                .map_or((rest, 1), |(b, c)| (b, c.parse().unwrap()));
            if rest.contains(',') {
                let sizes: Vec<usize> = rest.split(',').map(|n| n.parse().unwrap()).collect();
                let sizes: &'static [usize] = Vec::leak(sizes);
                let durability = match head {
                    "S" => Durability::Strict,
                    _ => Durability::Relaxed,
                };
                return Call::Sizes(durability, sizes);
            }
            match head {
                "S" => Call::Commit(Durability::Strict, count, bytes.parse().unwrap()),
                "R" => Call::Commit(Durability::Relaxed, count, bytes.parse().unwrap()),
                "M" if rest == "I" => Call::Rest,
                "M" => Call::Maintain(rest.parse().unwrap()),
                "G" => Call::Get(rest.parse().unwrap()),
                _ => panic!("unknown call {t}"),
            }
        })
        .collect()
}

/// A history from `REOPEN_SPEC`: `S<bytes>[x<count>]` a strict commit, `R...` a relaxed
/// one, `M<n>` maintain n times, `MI` maintain to rest; `REOPEN_HOST` app, every or set4;
/// `REOPEN_END` close, drop or lost; `REOPEN_DUMP` a directory for each refused image.
#[test]
#[ignore = "an instrument: one history named in the environment"]
fn reopen_history_from_the_environment() {
    let spec = std::env::var("REOPEN_SPEC").unwrap();
    let kind = match std::env::var("REOPEN_HOST").as_deref() {
        Ok("every") => Host::EveryFreeze,
        Ok("set4") => Host::Set4,
        Ok("one") => Host::FreezeOne,
        _ => Host::App,
    };
    let end = match std::env::var("REOPEN_END").as_deref() {
        Ok("drop") => End::Drop,
        Ok("lost") => End::PowerLost,
        _ => End::Close,
    };
    let found = run(
        kind,
        &parse(&spec),
        end,
        std::env::var_os("REOPEN_TRACE").is_some(),
    );
    for line in &found.trace {
        println!("{line}");
    }
    println!("answers {:?}", found.answers);
    println!("frames written inside a group {}", found.inside);
    println!(
        "slices that froze after uncovered records {}",
        found.uncovered
    );
    println!("barriers on a log by call {:?}", found.log_syncs);
    println!(
        "stores {} refused or misread {}",
        found.stores, found.bad_stores
    );
    let mut counts = BTreeMap::new();
    for line in &found.refused {
        *counts
            .entry(line.split(": ").skip(1).collect::<Vec<_>>().join(": "))
            .or_insert(0) += 1;
    }
    for (line, n) in counts {
        println!("  {n:5} {line}");
    }
    for line in found.refused.iter().take(4) {
        println!("  first: {line}");
    }
}

/// A random search: `REOPEN_SEARCH` histories (default 100) from seed `REOPEN_SEED`, each
/// of three to seven calls at an app's options or at one of the tests' option sets, ended
/// by a close, a drop or power lost inside a last call that is small. Prints each history
/// that left a refused or misread store, then every refusal and misreading by message.
/// `REOPEN_FIRST` skips the histories before it, drawing them as before.
#[test]
#[ignore = "an instrument: a random search sized in the environment"]
fn reopen_histories_at_random() {
    let var =
        |name: &str, default: u64| std::env::var(name).map_or(default, |v| v.parse().unwrap());
    let (count, seed) = (var("REOPEN_SEARCH", 100), var("REOPEN_SEED", 1));
    let first = var("REOPEN_FIRST", 0);
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut next = move |n: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % n
    };
    let (mut stores, mut bad, mut histories, mut inside) = (0, 0, 0, 0);
    let mut by: BTreeMap<String, usize> = BTreeMap::new();
    for i in 0..count {
        let app = next(2) == 0;
        let kind = match (app, next(3)) {
            (true, _) => Host::App,
            (false, 0) => Host::EveryFreeze,
            (false, 1) => Host::Set4,
            _ => Host::FreezeOne,
        };
        // `Set4`'s small parts leave many run files unnamed by a directory sync, and the cut
        // model's images double with each: its histories end in a close or a drop.
        let end = match [End::Close, End::Drop, End::PowerLost][next(3) as usize] {
            End::PowerLost if matches!(kind, Host::Set4) => End::Drop,
            end => end,
        };
        let mut calls: Vec<Call> = (0..3 + next(5))
            .map(|_| {
                let durability = [Relaxed, Strict][next(2) as usize];
                // A stop with power lost after large unsynced writes has tens of thousands
                // of images: those histories commit small batches only.
                let large = app && end != End::PowerLost;
                match (large, next(10)) {
                    (_, 0..=2) => Maintain(1 + next(4) as usize),
                    (_, 3) => Call::Get(1 + next(8) as usize),
                    (true, 4) => Call::Commit(durability, 8_192, 1),
                    (true, 5) => one(Relaxed, 4_126_000),
                    (true, 6..=7) => one(durability, 30_000 + next(30_000) as usize),
                    (false, 4..=5) => {
                        Call::Commit(durability, 1 + next(3) as usize, 1 + next(4_000) as usize)
                    }
                    _ => one(durability, 1 + next(4_000) as usize),
                }
            })
            .collect();
        if end == End::PowerLost {
            let last = match next(2) {
                0 => Maintain(1 + next(2) as usize),
                _ => one(
                    [Relaxed, Strict][next(2) as usize],
                    1 + next(4_000) as usize,
                ),
            };
            *calls.last_mut().unwrap() = last;
        }
        if i < first {
            continue;
        }
        if std::env::var_os("REOPEN_CALLS").is_some() {
            println!("history {i}: {calls:?}");
        }
        let started = std::time::Instant::now();
        let found = run(kind, &calls, end, false);
        histories += 1;
        println!(
            "history {i} {kind:?} {end:?}: {} stores, {} refused or misread, {:.1} s",
            found.stores,
            found.bad_stores,
            started.elapsed().as_secs_f64()
        );
        stores += found.stores;
        bad += found.bad_stores;
        inside += usize::from(found.inside > 0);
        if found.bad_stores > 0 {
            println!("  refusing: {calls:?}");
        }
        for line in &found.refused {
            let why = line.split(": ").skip(1).collect::<Vec<_>>().join(": ");
            *by.entry(why).or_insert(0) += 1;
        }
    }
    println!("seed {seed}: {histories} histories, {inside} wrote a frame inside a group");
    println!("stores {stores} refused or misread {bad}");
    for (why, n) in by {
        println!("  {n:6} {why}");
    }
}

use Call::{Maintain, Sizes};
use Durability::{Relaxed, Strict};

const fn one(durability: Durability, bytes: usize) -> Call {
    Call::Commit(durability, 1, bytes)
}

/// Runs the history and requires that it reached its shape (each call answered as
/// `answers` says, and a `maintain` wrote to the live log after a commit's record no barrier
/// had covered: a freeze after relaxed records) and that both decoders opened every store it
/// left with an acknowledged prefix.
fn opens(kind: Host, calls: &[Call], end: End, answers: &[&str]) {
    let found = run(kind, calls, end, false);
    assert_eq!(
        found.answers, answers,
        "the history's calls answered otherwise"
    );
    assert!(
        found.uncovered > 0,
        "no maintain wrote to the log after uncovered records"
    );
    assert!(found.stores > 0);
    assert!(
        found.bad_stores == 0,
        "{} of {} stores refused or misread; first: {:?}",
        found.bad_stores,
        found.stores,
        &found.refused[..found.refused.len().min(4)]
    );
}

/// As `opens` with power lost, and then each shorter prefix of `calls` with power lost
/// inside its last call, so a stop falls at every event of every call.
fn opens_cut_in_every_call(kind: Host, calls: &[Call], answers: &[&str]) {
    opens(kind, calls, End::PowerLost, answers);
    for k in 1..calls.len() {
        let found = run(kind, &calls[..k], End::PowerLost, false);
        assert_eq!(
            found.answers,
            answers[..k],
            "the calls before the cut answered otherwise"
        );
        assert!(found.stores > 0);
        assert!(
            found.bad_stores == 0,
            "power lost inside call {}: {} of {} stores refused or misread; first: {:?}",
            k - 1,
            found.bad_stores,
            found.stores,
            &found.refused[..found.refused.len().min(4)]
        );
    }
}

/// An app's options. A relaxed record opens a group and a freeze follows it; a strict record
/// takes the log past 64 KiB; the flush's publication makes the freeze's frame the oldest
/// the root names. Were that frame inside the relaxed record's group, the open would walk
/// from it into the group, past its origin, where the copy search could take never-written
/// zeros as the copy.
const APP_FROZEN_INSIDE_A_GROUP: [Call; 5] = [
    Call::Commit(Strict, 8192, 1),
    one(Relaxed, 40_000),
    Maintain(2),
    one(Strict, 20_000),
    Maintain(4),
];
const APP_ANSWERS: [&str; 5] = [
    "Ok(())",
    "Ok(())",
    "[Ok(true), Ok(true)]",
    "Ok(())",
    "[Ok(true), Ok(true), Ok(true), Ok(true)]",
];

#[test]
fn an_app_store_closed_after_a_freeze_inside_a_relaxed_group_opens() {
    opens(
        Host::App,
        &APP_FROZEN_INSIDE_A_GROUP,
        End::Close,
        &APP_ANSWERS,
    );
}

#[test]
fn an_app_store_dropped_after_a_freeze_inside_a_relaxed_group_opens() {
    opens(
        Host::App,
        &APP_FROZEN_INSIDE_A_GROUP,
        End::Drop,
        &APP_ANSWERS,
    );
}

/// An app's options. A bulk request refused for room forces the freeze of a segment that
/// holds one relaxed record, and power is lost inside the next strict commit. Were the next
/// segment's frame inside the group the first segment's frame began, a stop that lost the
/// frame's write and kept the next record's would leave an open, walking from the group's
/// origin, to take the lost frame's zeros and the new segment's first record as the group's
/// copy.
#[test]
fn an_app_store_opens_after_power_is_lost_where_a_segment_frame_did_not_land() {
    let calls = [
        one(Relaxed, 3_000),
        one(Relaxed, 4_126_000),
        Maintain(2),
        one(Strict, 100),
    ];
    let answers = ["Ok(())", "Err(Busy)", "[Ok(true), Ok(true)]", "Ok(())"];
    opens(Host::App, &calls, End::PowerLost, &answers);
}

/// As above, with the room refused by entries instead of bytes: a batch of the most
/// entries a request may carry beside one held entry is refused `Busy` and forces the same
/// freeze.
#[test]
fn an_app_store_opens_after_power_is_lost_where_a_frame_forced_by_entries_did_not_land() {
    let calls = [
        one(Relaxed, 3_000),
        Call::Commit(Relaxed, 24_544, 1),
        Maintain(2),
        one(Strict, 100),
    ];
    let answers = ["Ok(())", "Err(Busy)", "[Ok(true), Ok(true)]", "Ok(())"];
    opens(Host::App, &calls, End::PowerLost, &answers);
}

/// Config 43 of the random driver, reduced to six calls (`freeze_bytes: 1`). Were the second
/// segment frame inside the first's group, the walk would enter the group at that frame, and
/// the copy of the first segment's part would meet the copy search where the true copy of
/// its own part lies further on.
const SIX_CALLS: [Call; 5] = [
    one(Relaxed, 9_000),
    Maintain(2),
    Maintain(2),
    one(Relaxed, 15_400),
    one(Strict, 13_400),
];
const SIX_ANSWERS: [&str; 6] = [
    "Ok(())",
    "[Ok(true), Ok(true)]",
    "[Ok(true), Ok(true)]",
    "Ok(())",
    "Ok(())",
    "[Ok(true), Ok(true), Ok(true)]",
];

fn six_calls() -> Vec<Call> {
    let mut calls = SIX_CALLS.to_vec();
    calls.push(Maintain(3));
    calls
}

#[test]
fn the_six_call_history_opens_after_a_close() {
    opens(Host::EveryFreeze, &six_calls(), End::Close, &SIX_ANSWERS);
}

#[test]
fn the_six_call_history_opens_after_a_drop() {
    opens(Host::EveryFreeze, &six_calls(), End::Drop, &SIX_ANSWERS);
}

/// Config 7 of the random driver, reduced to seven calls.
const SEVEN_CALLS: [Call; 7] = [
    one(Strict, 4_300),
    Maintain(2),
    Maintain(2),
    one(Relaxed, 6),
    Maintain(3),
    one(Strict, 15_800),
    Maintain(3),
];
const SEVEN_ANSWERS: [&str; 7] = [
    "Ok(())",
    "[Ok(true), Ok(true)]",
    "[Ok(true), Ok(true)]",
    "Ok(())",
    "[Ok(true), Ok(true), Ok(true)]",
    "Ok(())",
    "[Ok(true), Ok(true), Ok(true)]",
];

#[test]
fn the_seven_call_history_opens_after_a_close() {
    opens(Host::EveryFreeze, &SEVEN_CALLS, End::Close, &SEVEN_ANSWERS);
}

#[test]
fn the_seven_call_history_opens_after_a_drop() {
    opens(Host::EveryFreeze, &SEVEN_CALLS, End::Drop, &SEVEN_ANSWERS);
}

/// Small parts (`Host::Set4`): two relaxed commits (5 and 7 B; 39, 1,333, 52 and 1,593 B),
/// `maintain` twice, which freezes after them, and power lost inside a strict commit of
/// 50 B.
#[test]
fn the_set_four_stop_inside_a_strict_commit_after_a_freeze_opens() {
    let calls = [
        Sizes(Relaxed, &[5, 7]),
        Sizes(Relaxed, &[39, 1_333, 52, 1_593]),
        Maintain(2),
        one(Strict, 50),
    ];
    let answers = ["Ok(())", "Ok(())", "[Ok(true), Ok(true)]", "Ok(())"];
    opens(Host::Set4, &calls, End::PowerLost, &answers);
}

/// As the power-lost app history, after an acknowledged strict commit: a bulk relaxed
/// commit takes the log past the replacement bound, so the rest moves the live segment to
/// a fresh file whose frame begins the group the next relaxed record joins. Where the
/// open refuses, the acknowledged commit is lost with the store. The rest takes 16 slices:
/// the freeze's barrier leaves the live log's durable end behind its physical end, so no fill
/// is owed where the publication's barrier once left them equal (`fill.rs:135`). It judges
/// 3,415 images (155 s in release), so it runs by name.
#[test]
#[ignore = "155 s in release: run by name"]
fn an_acknowledged_commit_survives_power_lost_where_a_segment_frame_did_not_land() {
    let calls = [
        one(Strict, 100),
        one(Relaxed, 4_126_000),
        Call::Rest,
        one(Relaxed, 3_000),
        one(Relaxed, 4_126_000),
        Maintain(2),
        one(Strict, 100),
    ];
    let answers = [
        "Ok(())",
        "Ok(())",
        "16 slices",
        "Ok(())",
        "Err(Busy)",
        "[Ok(true), Ok(true)]",
        "Ok(())",
    ];
    opens(Host::App, &calls, End::PowerLost, &answers);
}

/// The smallest history that freezes after relaxed records (`freeze_bytes: 1`): two relaxed
/// commits, then the slices that freeze, with power lost inside each call in turn. A frame
/// inside their group could land where the second record did not, and both decoders refuse
/// that layout ("live log starts at the wrong commit").
#[test]
fn a_freeze_after_two_relaxed_commits_opens_after_power_is_lost() {
    let calls = [one(Relaxed, 100), one(Relaxed, 100), Maintain(2)];
    let answers = ["Ok(())", "Ok(())", "[Ok(true), Ok(true)]"];
    opens_cut_in_every_call(Host::FreezeOne, &calls, &answers);
}

/// As above, then a relaxed commit into the new segment, with power lost inside each call in
/// turn. A frame inside the earlier group could be lost where the record after it landed, and
/// both decoders refuse that layout.
#[test]
fn a_record_after_a_freeze_after_relaxed_commits_opens_after_power_is_lost() {
    let calls = [
        one(Relaxed, 100),
        one(Relaxed, 100),
        Maintain(2),
        one(Relaxed, 100),
    ];
    let answers = ["Ok(())", "Ok(())", "[Ok(true), Ok(true)]", "Ok(())"];
    opens_cut_in_every_call(Host::FreezeOne, &calls, &answers);
}

/// A freeze makes a barrier on the live log only where records a barrier has not covered
/// are open there, and the flush's publication after it then makes none: the barrier that
/// covers the frame its root names is the freeze's, moved earlier. After a strict commit
/// the freeze makes none, and the publication none: its root names the live frame at the
/// strict commit's synced end, where an open that finds no frame reads the segment empty.
#[test]
fn a_freeze_covers_an_open_group_and_its_publication_covers_nothing_more() {
    let slices = [Maintain(1); 8];
    let relaxed: Vec<Call> = [one(Relaxed, 100), one(Relaxed, 100)]
        .into_iter()
        .chain(slices)
        .collect();
    let found = run(Host::FreezeOne, &relaxed, End::Close, false);
    assert_eq!(found.log_syncs, [0, 0, 0, 1, 0, 0, 0, 0, 0, 0], "{found:?}");
    assert!(found.bad_stores == 0, "{found:?}");
    let strict: Vec<Call> = [one(Relaxed, 100), one(Strict, 100)]
        .into_iter()
        .chain(slices)
        .collect();
    let found = run(Host::FreezeOne, &strict, End::Close, false);
    assert_eq!(found.log_syncs, [0, 1, 0, 0, 0, 0, 0, 0, 0, 0], "{found:?}");
    assert!(found.bad_stores == 0, "{found:?}");
}

/// The offsets of the units of `log` that begin a segment frame or its copy: a group frame
/// (`ExGroup2` or `ExEntry2`) whose logical offset, bytes 48 to 56 of its header, is all ones.
fn segment_frames(log: &[u8]) -> Vec<usize> {
    let unit = exact_store_web::native::UNIT;
    (0..log.len() / unit)
        .map(|i| i * unit)
        .filter(|&at| {
            let h = &log[at..at + 56];
            (&h[..8] == b"ExGroup2" || &h[..8] == b"ExEntry2") && h[48..56] == [0xff; 8]
        })
        .collect()
}

/// The freeze's barrier, denied by the system, answers `AccessDenied` from the slice that
/// freezes (the second, as the count test's trace shows), with nothing written to the live
/// log after it; the store the handle leaves opens whole in both decoders.
#[test]
fn a_denied_freeze_barrier_keeps_its_name_and_writes_no_frame() {
    let root = tempfile::tempdir().unwrap();
    let host = host(Host::FreezeOne);
    let mut h = host.create(root.path(), 11, 1).unwrap();
    let mut model = Model {
        states: vec![State::new()],
        acked: 0,
        next_key: 0,
    };
    for _ in 0..2 {
        let (batch, state) = model.batch(std::iter::once(100));
        h.commit(&batch, Relaxed).unwrap();
        model.states.push(state);
    }
    let log = fs::read_dir(root.path())
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.is_dir())
        .unwrap()
        .join("l2");
    let ino = std::os::unix::fs::MetadataExt::ino(&fs::metadata(&log).unwrap());
    let Disk::Two(v) = &h.disk else {
        unreachable!()
    };
    let denied = std::rc::Rc::new(std::cell::Cell::new(false));
    let once = denied.clone();
    v.borrow().names.inject(move |op| match op {
        NativeOp::Sync(id) if *id == ino && !once.get() => {
            once.set(true);
            Some(io::ErrorKind::PermissionDenied)
        }
        _ => None,
    });
    host.events.borrow_mut().clear();
    let first = h.maintain();
    let ops = std::mem::take(&mut *host.events.borrow_mut());
    assert_eq!(first, Ok(true), "the first slice: {ops:?}");
    assert!(!denied.get());
    let second = h.maintain();
    let ops = std::mem::take(&mut *host.events.borrow_mut());
    assert!(
        matches!(second, Err(Refusal::AccessDenied(_))),
        "the freezing slice answered {second:?}"
    );
    let at = ops
        .iter()
        .position(|op| matches!(op, NativeOp::Sync(id) if *id == ino))
        .expect("no barrier on the log in the freezing slice");
    assert!(
        ops[..at]
            .iter()
            .any(|op| matches!(op, NativeOp::Write(id, ..) if *id == ino)),
        "no copy before the barrier: {ops:?}"
    );
    assert!(
        !ops[at..]
            .iter()
            .any(|op| matches!(op, NativeOp::Write(id, ..) if *id == ino)),
        "a write to the log after the denied barrier: {ops:?}"
    );
    // The live log read back holds the first segment's frame and its copy, and no other:
    // the frame was not written before the denied barrier either.
    let frames = segment_frames(&fs::read(&log).unwrap());
    assert_eq!(
        frames,
        [4096, 8192],
        "segment frames in the live log after the denial"
    );
    drop(h);
    let image = Tree::take(root.path()).image();
    let hi = model.states.len() - 1;
    let bad = judge(
        &image,
        Host::FreezeOne,
        None,
        &model,
        hi,
        "after the denial",
    );
    assert!(bad.is_empty(), "{bad:?}");
    let (rows, _) = reader(&image).unwrap();
    assert_eq!(rows.len(), 2);
}

/// A freeze as the first log write after an open that owes the floor of the chain's copied
/// group (`resume_covered_group`): a relaxed and a strict commit, a drop, an open as an app
/// starts, then slices to rest. The first slice writes the old group's floor at the chain's
/// end and the new segment's frame after it with no barrier between; the publication's barrier
/// covers both. Power is lost at every event from the open's first to the last slice's; every
/// store left opens as an app starts with an acknowledged state, takes a relaxed and a strict
/// commit and reads both, closes, and opens again with both.
#[test]
#[ignore = "17,535 stores, 152 s in release: run by name"]
fn a_freeze_first_after_an_open_that_owes_a_floor_opens_after_power_is_lost() {
    let root = tempfile::tempdir().unwrap();
    let writer = host(Host::FreezeOne);
    let base = Tree::take(root.path());
    let mut model = Model {
        states: vec![State::new()],
        acked: 0,
        next_key: 0,
    };
    let mut h = writer.create(root.path(), 11, 1).unwrap();
    for durability in [Relaxed, Strict] {
        let (batch, state) = model.batch(std::iter::once(100));
        h.commit(&batch, durability).unwrap();
        model.states.push(state);
    }
    model.acked = model.states.len() - 1;
    drop(h);
    let from = writer.events.borrow().len();
    let (mut h, _) = writer.open_next(root.path()).unwrap();
    let mut slices = vec![h.maintain()];
    while slices.last() == Some(&Ok(true)) && slices.len() < 64 {
        slices.push(h.maintain());
    }
    drop(h);
    let events = std::mem::take(&mut *writer.events.borrow_mut());
    let hi = model.states.len() - 1;
    let mut seen = std::collections::BTreeSet::new();
    let mut bad = Vec::new();
    for stop in from..=events.len() {
        let mut m = base.model();
        for e in &events[..stop] {
            m.step(e);
        }
        m.images(root.path(), |image| {
            if !seen.insert(digest(&image)) {
                return;
            }
            let dir = materialize(&image);
            let host = host(Host::FreezeOne);
            let what = format!("stop at event {stop}");
            let mut h = match host.open_next(dir.path()) {
                Ok((h, _)) => h,
                Err(e) => return bad.push(format!("{what}: open refused {e:?}")),
            };
            match all_rows(&h) {
                Ok(rows) if model.find(&rows, hi).is_some() => {}
                other => return bad.push(format!("{what}: rows {other:?}")),
            }
            if let Some(e) = writes_after_open(&mut h, &what) {
                return bad.push(e);
            }
            if let Err(e) = host.close(h) {
                return bad.push(format!("{what}: close refused {e:?}"));
            }
            match host.open_next(dir.path()) {
                Ok((h, _)) => match (h.get(b"z1"), h.get(b"z2")) {
                    (Ok(Some(_)), Ok(Some(_))) => {}
                    other => bad.push(format!("{what}: after the second open {other:?}")),
                },
                Err(e) => bad.push(format!("{what}: second open refused {e:?}")),
            }
        });
    }
    println!(
        "slices {slices:?}; {} events from the open; {} stores",
        events.len() - from,
        seen.len()
    );
    assert!(!seen.is_empty());
    assert!(
        bad.is_empty(),
        "{} of {} stores: {:?}",
        bad.len(),
        seen.len(),
        &bad[..bad.len().min(3)]
    );
}
