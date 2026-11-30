//! The pool under the crash model of LLP 1172.026.004.000 §2: the store's schedules driven
//! through the pool over the faulting disk, and one seeded pool refused by each check.
use crate::pool;
use exact_store_api::{Batch, Bound, Durability, Operation, Range, Refusal, Store};
use exact_store_faults::{
    explore, Durability as CrashDurability, Edit, Files, Image, Limits, OpenError, Report, Rows,
    Rule, Step, Subject,
};
use exact_store_files::{FileInventory, FileLayer, FileRequests, Refusal as FileRefusal};
use pool::{Asked, Seed, FILES, PIECE, UNIT};
use rig::{Rig, Served};
use std::collections::BTreeSet;

mod abandon;
mod burst;
#[allow(dead_code)]
#[path = "../../../web/tests/checks/crash_schedules.rs"]
mod crash_schedules;
mod even;
mod fresh;
mod later;
mod lengths;
mod pace;
mod ranges;
mod read_only;
mod rig;
mod six;
mod space;
mod yields;

const ALL: Range<'static> = Range {
    lo: Bound::Unbounded,
    hi: Bound::Unbounded,
    limit: usize::MAX,
    reverse: false,
};

fn rows(store: &impl Store) -> Rows {
    let mut found = Vec::new();
    store
        .range(ALL, &mut |key, value| {
            found.push((key.to_vec(), value.to_vec()));
            true
        })
        .unwrap();
    found
}

fn put(key: u8) -> Batch {
    Batch::new([Operation::Put(vec![key], vec![key])]).unwrap()
}

const SEEDS: [Seed; 6] = [
    Seed::Sound,
    Seed::UnflushedUnit,
    Seed::UnitOverStaleBytes,
    Seed::FreedByUnit,
    Seed::UncheckedUnit,
    Seed::ReusesHeld,
];

/// The explorer's subject: the store over a pool whose large writes are cut into pieces of
/// `PIECES` units, so a commit of a few units is explored as several raw writes.
struct Pooled<const SEED: usize, const PIECES: usize>(Served);

impl<const SEED: usize, const PIECES: usize> Subject for Pooled<SEED, PIECES> {
    fn open(files: Files, epoch: u64) -> Result<Self, OpenError> {
        let rig = Rig::new(files, PIECES * UNIT, SEEDS[SEED]);
        // The explorer's rule is that a refused file call refuses its commit, and a pool
        // step refused in a commit's reply leaves the commit accepted. So its subject is a
        // worker left alone after its open, whose own calls have taken the steps the open
        // left; the maintenance cycle below takes them in the replies, as a busy worker does.
        let store = rig.settled(epoch).map_err(|failure| {
            let error = match failure.refusal {
                Refusal::CannotRecover(_) => return OpenError::CannotRecover,
                Refusal::Full => FileRefusal::NoSpace,
                error => FileRefusal::Host(error.to_string()),
            };
            if failure.during_repair {
                OpenError::Repair(error)
            } else {
                OpenError::File(error)
            }
        })?;
        assert_eq!(rig.short.get(), 0, "the pool was too small");
        // The explorer models writer admission. A handle stopped on a full disk reads and
        // asks for no file, and is no writer.
        if store.store.needed().is_empty() {
            return Err(OpenError::Repair(FileRefusal::NoSpace));
        }
        Ok(Self(store))
    }

    fn commit(&mut self, durability: CrashDurability, edits: &[Edit]) -> Result<(), FileRefusal> {
        let batch = Batch::new(edits.iter().map(|edit| match edit {
            Edit::Put(key, value) => Operation::Put(key.clone(), value.clone()),
            Edit::Delete(key) => Operation::Delete(key.clone()),
        }))
        .unwrap();
        let durability = match durability {
            CrashDurability::Strict => Durability::Strict,
            CrashDurability::Relaxed => Durability::Relaxed,
        };
        self.0
            .commit(&batch, durability)
            .map_err(|error| match error {
                Refusal::Full => FileRefusal::NoSpace,
                Refusal::HostFailure(reason) if reason.contains("ran out of space") => {
                    FileRefusal::NoSpace
                }
                error => FileRefusal::Host(error.to_string()),
            })
    }

    fn entries(&self) -> Rows {
        rows(&self.0)
    }
}

/// The store's own log scripts. The log is numbered file 2, which the pool holds in its
/// first file, raw file 2, one unit in: a damaged byte moves by that unit.
fn scripts(seeds: u64) -> impl Iterator<Item = (u64, Vec<Step>)> {
    crash_schedules::log_scripts(seeds).map(|(seed, mut script)| {
        for step in &mut script {
            if let Step::Corrupt { offset, .. } = step {
                *offset += UNIT as u64;
            }
        }
        (seed, script)
    })
}

#[allow(
    clippy::result_large_err,
    reason = "The pool checks pass through the explorer's replay line and report inline."
)]
fn explored<const SEED: usize, const PIECES: usize>(
    seeds: u64,
    limits: Limits,
) -> Result<Report, exact_store_faults::Finding> {
    let mut total = Report::default();
    for (seed, script) in scripts(seeds) {
        let report = explore::<Pooled<SEED, PIECES>>(seed, &script, limits)?;
        total.exhaustive_points += report.exhaustive_points;
        total.sampled_points += report.sampled_points;
        total.exhaustive_states += report.exhaustive_states;
        total.sampled_states += report.sampled_states;
    }
    Ok(total)
}

const LIMITS: Limits = Limits {
    exhaustive: 16,
    samples: 4,
};

fn log_schedules<const PIECES: usize>(seeds: u64, limits: Limits) {
    let start = std::time::Instant::now();
    let report = explored::<0, PIECES>(seeds, limits).unwrap_or_else(|finding| panic!("{finding}"));
    println!(
        "pool explorer, pieces of {PIECES} units, {seeds} seeds and two scripts: {} points, {} images, {:?}",
        report.exhaustive_points + report.sampled_points,
        report.exhaustive_states + report.sampled_states,
        start.elapsed()
    );
    assert!(report.exhaustive_states >= 12 && report.sampled_states >= 8);
}

/// Pieces of two units, so each commit of a few units is several raw writes.
#[test]
#[ignore = "hourly"]
fn the_pool_survives_the_log_schedules() {
    log_schedules::<2>(2, LIMITS);
}

/// The wider search, and the module's own piece of 1 MiB, which splits no write here.
#[test]
#[ignore = "longer crash search"]
fn hourly_the_pool_survives_the_log_schedules() {
    let limits = Limits {
        exhaustive: 256,
        samples: 32,
    };
    log_schedules::<2>(32, limits);
    log_schedules::<{ PIECE / UNIT }>(2, LIMITS);
    println!("pool lost names: {:?}", lost_names(1, false).unwrap());
}

#[test]
fn seeded_pool_that_reuses_a_held_file_is_refused() {
    let finding = explored::<5, 2>(1, LIMITS).expect_err("the explorer accepted the seed");
    println!("{finding}");
    assert_eq!(finding.rule, Rule::Refusal);
}

/// Each manifest slot of an image, read as LLP 1172.026.004.000 §6 lays it out: the files
/// the newer one names and its newest run, and the log it reserves when it names none.
fn named(image: &Image) -> (BTreeSet<u32>, u32) {
    let word = |bytes: &[u8], at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let slot = [0, 1]
        .into_iter()
        .filter_map(|slot| image.get(&slot).filter(|bytes| bytes.len() == 184))
        .max_by_key(|bytes| u64::from_le_bytes(bytes[16..24].try_into().unwrap()))
        .expect("an open store has a manifest");
    let runs = word(slot, 36) as usize;
    let at = 40 + 16 * runs;
    let logs = word(slot, at) as usize;
    let mut files: BTreeSet<u32> = (0..logs).map(|log| word(slot, at + 4 + 4 * log)).collect();
    files.extend((0..runs).map(|run| word(slot, 40 + 16 * run)));
    if logs == 0 {
        files.insert(word(slot, 32) - 1);
    }
    (files, if runs == 0 { 0 } else { word(slot, 40) })
}

/// Opens a crash image as a new worker would and returns its rows. The open takes no
/// step, so it can leave a finished file held and a needed one not: the rows are read
/// there, and again once the worker's own calls have taken the steps. The inventory is
/// then the files the manifest names and the files the store asked for, and no other.
fn reopened(image: &Image, seed: Seed, epoch: u64) -> Result<Rows, String> {
    let rig = Rig::new(Files::from_image(image.clone()), PIECE, seed);
    let mut store = rig
        .open(epoch)
        .map_err(|failure| failure.refusal.to_string())?;
    let found = rows(&store);
    store.steps().map_err(|refusal| refusal.to_string())?;
    if rows(&store) != found {
        return Err("the steps an open left changed the rows".into());
    }
    let (mut wanted, _) = named(&rig.disk.crash().resolve("-").unwrap());
    wanted.extend(store.store.needed());
    wanted.extend([0, 1]);
    let present: BTreeSet<u32> = rig.pool.present().into_iter().collect();
    if present != wanted {
        return Err(format!(
            "the pool holds {present:?} and the store needs {wanted:?}"
        ));
    }
    if rig.short.get() != 0 {
        return Err("the pool was too small".into());
    }
    Ok(found)
}

fn crash_images(crash: &exact_store_faults::Crash, search: (usize, usize)) -> Vec<Image> {
    crash
        .states(17, search.0, search.1)
        .images
        .into_keys()
        .collect()
}

#[derive(Default)]
struct Cycle {
    cuts: usize,
    images: usize,
    distinct: usize,
    held: usize,
    calls: Vec<usize>,
    /// Those of `calls` the pool made to hand a file out or take one back.
    served: Vec<usize>,
}

/// The store's maintenance schedule (commits, a freeze, a rewrite in slices, a publish and
/// a reclaim, with commits between) through the pool. Every raw file call of the store and
/// of the pool's own steps is a crash point, and `fail_at` refuses one of them for space.
/// A refused call of the store ends the schedule. A refused step of the pool, when `retry`,
/// does not: the worker's reply carries it, the next accepted call retries, and the
/// schedule runs on to its reclaim with every later raw call a crash point.
fn cycle(
    source: &Image,
    seed: Seed,
    fail_at: Option<usize>,
    retry: bool,
    seen: &mut BTreeSet<Image>,
) -> Result<Cycle, String> {
    let rig = Rig::new(Files::from_image(source.clone()), 2 * UNIT, seed);
    if let Some(call) = fail_at {
        rig.disk.fail_at(call, FileRefusal::NoSpace);
    }
    rig.retried.set(retry.then_some(0));
    rig.steps.set((0, REPLY_STEPS.get()));
    let store = match rig.open_in(&rig.rewriting(1200), 1) {
        Ok(store) => store,
        Err(failure) if fail_at.is_some() => {
            assert_eq!(failure.refusal, Refusal::Full);
            for image in crash_images(&rig.disk.crash(), (1, 0)) {
                reopened(&image, seed, 1)?;
            }
            return Ok(Cycle::default());
        }
        Err(failure) => return Err(failure.refusal.to_string()),
    };
    rig.trace.borrow_mut().cuts = Some(Vec::new());
    let (_, old_run) = named(source);
    let search = if fail_at.is_some() { (1, 0) } else { (12, 3) };
    let mut report = Cycle::default();
    let mut owed = (Vec::new(), Vec::new());
    let mut flushes = 0;
    crash_schedules::maintenance_cycle(
        &rig.disk,
        store,
        fail_at.is_some() && !retry,
        (),
        |store| {
            rig.trace.borrow_mut().cuts.as_mut().unwrap().clear();
            let before = rig.calls().total() as usize;
            let flushed = rig.trace.borrow().pool_flushes;
            let result = store.maintain();
            let mut trace = rig.trace.borrow_mut();
            flushes = flushes.max(trace.pool_flushes - flushed);
            crash_schedules::Slice {
                phase: (),
                before,
                cuts: std::mem::take(trace.cuts.as_mut().unwrap()),
                result,
                reclaimed: {
                    owed = (
                        store.store.finished().to_vec(),
                        store.store.needed().to_vec(),
                    );
                    store.store.finished().contains(&old_run)
                },
                frozen: trace.manifest_logs == 2,
            }
        },
        |cut, call| {
            report.cuts += 1;
            report.calls.extend(call);
            for image in crash_images(&cut.crash, search) {
                report.images += 1;
                if !seen.insert(image.clone()) {
                    continue;
                }
                report.distinct += 1;
                let found = reopened(&image, seed, 1)?.into_iter().collect();
                if !cut.views.contains(&found) {
                    return Err(
                        "a crash image reopened to rows the model does not allow".to_owned()
                    );
                }
            }
            Ok(())
        },
    )?;
    if rig.short.get() != 0 {
        return Err("the pool was too small".into());
    }
    if retry && rig.retried.get() != Some(1) {
        return Err(format!("the pool refused {:?} steps", rig.retried.get()));
    }
    if fail_at.is_none() || retry {
        // The calls after the cycle's last take the steps it left, a refused one among them.
        let mut asked = Asked(&owed.0, &owed.1);
        if rig.serve(true, &mut asked, usize::MAX, |_| Ok(())) != Ok(false) {
            return Err("the pool's last steps were refused".into());
        }
        report.images += 1;
        reopened(&rig.disk.crash().resolve("-").unwrap(), seed, 1)?;
        taken_back_files_are_empty(&rig)?;
    }
    if flushes > 1 {
        return Err(format!(
            "a maintenance reply held {flushes} of the pool's flushes"
        ));
    }
    report.held = rig.held.get();
    let served = rig.trace.borrow().served.clone();
    report.served = served.into_iter().map(|call| call as usize).collect();
    Ok(report)
}

fn run_source(seed: Seed) -> Image {
    let rig = Rig::new(Files::default(), PIECE, seed);
    let store = rig
        .open_in(&rig.rewriting(Options::default().slice_bytes), 1)
        .unwrap();
    let image = crash_schedules::run_source(&rig.disk, store, |_| {});
    assert_eq!(rig.short.get(), 0);
    image
}

use exact_store_web::{Options, WebStore};

#[test]
#[ignore = "hourly"]
fn every_maintenance_call_through_the_pool_can_crash_or_refuse() {
    let start = std::time::Instant::now();
    let source = run_source(Seed::Sound);
    let mut seen = BTreeSet::new();
    let whole = cycle(&source, Seed::Sound, None, false, &mut seen).unwrap();
    assert!(
        whole.cuts >= 80 && whole.distinct >= 200,
        "{} {}",
        whole.cuts,
        whole.distinct
    );
    assert!(whole.held <= HELD, "{} files held at once", whole.held);
    let mut refused = 0;
    for &call in &whole.calls {
        refused += cycle(&source, Seed::Sound, Some(call), false, &mut seen)
            .unwrap()
            .images;
    }
    let retried = retried_steps(&source, &whole, Seed::Sound, &mut seen).unwrap();
    println!(
        "pool maintenance cycle: {} crash points, {} images, {} distinct, {} refused calls with {refused} images, {} refused pool steps retried with {} images, at most {} files held, {:?}",
        whole.cuts, whole.images, whole.distinct, whole.calls.len(), retried.0, retried.1, whole.held, start.elapsed()
    );
}

/// The most the cycle holds at once. Its two flushes each write a run above the source's,
/// and the join of the three takes the source's run: those runs, the logs, the join's
/// output and the two files asked for ahead are seven at most.
const HELD: usize = 7;

std::thread_local! {
    /// The pool steps a cycle's worker takes in a reply. The module takes one.
    static REPLY_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(1) };
}

#[test]
fn seeded_worker_that_takes_two_pool_steps_in_a_reply_is_refused() {
    REPLY_STEPS.set(2);
    let source = run_source(Seed::Sound);
    let finding = cycle(&source, Seed::Sound, None, false, &mut BTreeSet::new()).err();
    let expected = "a maintenance reply held 2 of the pool's flushes";
    assert_eq!(finding.as_deref(), Some(expected));
}

/// The module's open takes no pool step and each later reply one (W10). After a first
/// open the pool holds the first log alone, and each of the two replies that hand out a
/// file asked for ahead makes the writer check's two lengths and two reads, one write and
/// one flush. An idle call with nothing owed makes no call.
#[test]
fn an_open_takes_no_pool_step_and_each_reply_after_it_one() {
    let rig = Rig::new(Files::default(), PIECE, Seed::Sound);
    let mut store = rig.open(1).unwrap();
    assert_eq!(rig.pool.present(), [0, 1, 2]);
    let calls = |before: rig::Calls| {
        let after = rig.calls();
        [
            after.lengths - before.lengths,
            after.reads - before.reads,
            after.writes - before.writes,
            after.trims - before.trims,
            after.flushes - before.flushes,
        ]
    };
    for (held, more) in [(4, true), (5, false)] {
        let before = rig.calls();
        assert_eq!(store.maintain(), Ok(more));
        assert_eq!(
            (rig.pool.present(), calls(before)),
            ((0..held).collect(), [2, 2, 1, 0, 1])
        );
    }
    let before = rig.calls();
    assert_eq!((store.maintain(), calls(before)), (Ok(false), [0; 5]));
}

/// Each write, truncate and flush of a hand-out and of a take-back in the cycle, refused
/// for space. The call the store accepted stands, the next accepted call retries the step,
/// and the cycle runs on: every later crash image reopens to rows the model allows, with
/// each numbered file in one pool file. Returns the steps refused and the images reopened.
fn retried_steps(
    source: &Image,
    whole: &Cycle,
    seed: Seed,
    seen: &mut BTreeSet<Image>,
) -> Result<(usize, usize), String> {
    let steps = whole
        .calls
        .iter()
        .filter(|call| whole.served.contains(call));
    let mut count = (0, 0);
    for &call in steps {
        let report = cycle(source, seed, Some(call), true, seen)
            .map_err(|finding| format!("pool step at raw call {call} refused: {finding}"))?;
        if report.held > HELD {
            return Err(format!("{} files held at once", report.held));
        }
        count = (count.0 + 1, count.1 + report.images);
    }
    // The write and the flush of a hand-out after the freeze, and the truncate and the
    // flush of a take-back after the publish, at least.
    if count.0 < 4 {
        return Err(format!("only {} pool steps were refused", count.0));
    }
    Ok(count)
}

/// An open as the worker makes it, over the fixed names an image holds (`load` in
/// `file-layer.mjs`). A slot that is missing beside a file with bytes may have held the
/// newer manifest, so the worker refuses; `one_slot` is a worker that opens from the other.
/// Any other missing name is made again, empty.
fn worker_open(names: &Image, one_slot: bool) -> Result<Rows, String> {
    let lone = names.len() == 1 && names.get(&0).is_some_and(|slot| slot.is_empty());
    if !names.is_empty() && !names.contains_key(&0) && !one_slot {
        return Err("manifest file 0 is missing".into());
    }
    if !names.is_empty() && !names.contains_key(&1) && !lone && !one_slot {
        return Err("manifest file 1 is missing".into());
    }
    reopened(names, Seed::Sound, 1)
}

/// Every subset of the fourteen names lost, from one image in `step` of those the cycle's cuts
/// leave. Losing all fourteen opens a new store, which is the first open's known exposure.
/// Anything less is refused or opens with the rows the whole directory holds, never an
/// older state. Returns the opens that were whole, refused and new.
fn lost_names(step: usize, one_slot: bool) -> Result<[usize; 3], String> {
    let source = run_source(Seed::Sound);
    let mut seen = BTreeSet::from([Image::new(), source.clone()]);
    cycle(&source, Seed::Sound, None, false, &mut seen)?;
    let mut count = [0; 3];
    for mut names in seen.into_iter().step_by(step) {
        for raw in 0..2 + FILES as u32 {
            names.entry(raw).or_default();
        }
        // An image that does not open whole is a crash image the store refuses anyway.
        let Ok(whole) = worker_open(&names, false) else {
            continue;
        };
        for lost in 1..1u32 << names.len() {
            let mut left = names.clone();
            left.retain(|raw, _| lost & (1 << raw) == 0);
            match worker_open(&left, one_slot) {
                Err(_) => count[1] += 1,
                Ok(rows) if left.is_empty() && rows.is_empty() => count[2] += 1,
                Ok(rows) if rows == whole && !left.is_empty() => count[0] += 1,
                Ok(_) => {
                    return Err(format!(
                        "an open after names {lost:#b} were lost read an older state"
                    ))
                }
            }
        }
    }
    Ok(count)
}

#[test]
#[ignore = "hourly"]
fn an_open_after_any_names_are_lost_refuses_or_reads_every_acknowledged_row() {
    let start = std::time::Instant::now();
    let [whole, refused, new] = lost_names(4, false).unwrap();
    println!(
        "pool lost names: {whole} opens whole, {refused} refused, {new} new stores, {:?}",
        start.elapsed()
    );
    assert!(
        whole >= 2_000 && refused >= 20_000 && new >= 20,
        "{whole} {refused} {new}"
    );
}

#[test]
fn seeded_worker_that_opens_from_one_slot_is_refused() {
    let finding = lost_names(4, true).unwrap_err();
    println!("{finding}");
    assert!(
        finding.ends_with("were lost read an older state"),
        "{finding}"
    );
}

/// A pool file that holds no numbered file holds no byte, once every step has returned.
fn taken_back_files_are_empty(rig: &Rig) -> Result<(), String> {
    let mut disk = rig.disk.clone();
    let filled = (2..2 + FILES as u32).filter(|&raw| disk.len(raw).is_ok_and(|length| length != 0));
    if filled.count() != rig.pool.present().len() - 2 {
        return Err("a pool file taken back still holds bytes".into());
    }
    Ok(())
}

#[test]
fn seeded_pool_that_writes_a_second_unit_after_a_refused_hand_out_is_refused() {
    let source = run_source(Seed::Sound);
    let mut seen = BTreeSet::new();
    let whole = cycle(&source, Seed::Sound, None, false, &mut seen).unwrap();
    let finding = retried_steps(&source, &whole, Seed::SecondUnit, &mut seen).unwrap_err();
    println!("{finding}");
    assert!(
        finding.ends_with("refused: store cannot recover: two pool files hold one file number"),
        "{finding}"
    );
}

#[test]
fn seeded_pool_that_frees_a_file_by_its_unit_is_refused() {
    let source = run_source(Seed::Sound);
    let finding = cycle(
        &source,
        Seed::FreedByUnit,
        None,
        false,
        &mut BTreeSet::new(),
    )
    .err()
    .expect("the cycle accepted the seed");
    assert_eq!(finding, "a pool file taken back still holds bytes");
    assert_eq!(destroyed(Seed::FreedByUnit).unwrap_err(), finding);
}

/// A destroy through the pool, crashed and refused at every raw call: each image reopens
/// to the rows before it or to none, and to none once it has returned.
fn destroyed(seed: Seed) -> Result<usize, String> {
    let source = Rig::new(Files::default(), PIECE, Seed::Sound);
    let mut store = source.open(1).unwrap();
    store.commit(&put(1), Durability::Strict).unwrap();
    store.commit(&put(2), Durability::Relaxed).unwrap();
    drop(store);
    let image = source.disk.crash().resolve("-").unwrap();
    let before = reopened(&image, Seed::Sound, 1)?;
    assert_eq!(before, [(vec![1], vec![1])]);
    let rig = Rig::new(Files::from_image(image.clone()), PIECE, seed);
    rig.trace.borrow_mut().cuts = Some(Vec::new());
    rig.destroy().map_err(|refusal| refusal.to_string())?;
    taken_back_files_are_empty(&rig)?;
    let cuts = rig.trace.borrow_mut().cuts.take().unwrap();
    let mut count = 0;
    for done in crash_images(&rig.disk.crash(), (96, 16)) {
        count += 1;
        if !reopened(&done, seed, 2)?.is_empty() {
            return Err("a destroyed store's rows came back".into());
        }
    }
    let mut failure = None;
    count += crash_schedules::destroy_cuts(
        &image,
        cuts,
        |disk| Rig::new(disk.clone(), PIECE, seed).destroy(),
        |image| match reopened(&image, seed, 2) {
            Ok(found) if found.is_empty() || found == before => {}
            Ok(_) => failure = Some("a crashed destroy left other rows".to_owned()),
            Err(error) => failure = Some(error),
        },
    );
    failure.map_or(Ok(count), Err)
}

/// A destroy whose take-backs never ran, in a pool with no free file. The tombstone names
/// no file, so the next open takes the old files back before it hands out the first log.
fn opened_after_a_destroy_over_a_full_pool(seed: Seed) -> Result<Rows, String> {
    let rig = Rig::new(Files::default(), PIECE, Seed::Sound);
    let mut store = rig.settled(1).unwrap();
    store.commit(&put(1), Durability::Strict).unwrap();
    drop(store);
    let mut disk = rig.disk.clone();
    for (raw, number) in (2 + 3..2 + FILES as u32).zip(30..) {
        disk.create(raw).unwrap();
        disk.write(raw, 0, &text_unit(1, number)).unwrap();
        disk.write(raw, UNIT as u64, b"old").unwrap();
        disk.flush(raw).unwrap();
    }
    let full = Rig::new(
        Files::from_image(disk.crash().resolve("-").unwrap()),
        PIECE,
        seed,
    );
    full.pool.scan(FILES).unwrap();
    assert_eq!(full.pool.present().len(), 2 + FILES);
    exact_store_web::WebDirectory::new(full.clone())
        .destroy_checked(std::path::Path::new(""))
        .unwrap();
    reopened(&full.disk.crash().resolve("-").unwrap(), seed, 2)
}

#[test]
fn an_open_takes_back_what_a_destroy_left_before_it_hands_out_the_first_log() {
    assert_eq!(
        opened_after_a_destroy_over_a_full_pool(Seed::Sound),
        Ok(vec![])
    );
}

#[test]
fn seeded_pool_that_hands_out_the_first_log_before_it_takes_back_is_refused() {
    let finding = opened_after_a_destroy_over_a_full_pool(Seed::HandsOutFirst).unwrap_err();
    assert_eq!(
        finding,
        "store cannot recover: no pool file is free for the first log"
    );
}

#[test]
fn a_destroy_through_the_pool_can_crash_or_refuse_at_every_call() {
    let images = destroyed(Seed::Sound).unwrap();
    println!("pool destroy: {images} images");
    assert!(images >= 40, "{images}");
}

/// A hand-out, crashed at each of its steps and after it. The pool files start with bytes
/// that are no unit, as a crashed hand-out or take-back can leave them.
fn handed_out(seed: Seed) -> Result<usize, &'static str> {
    let mut disk = Files::default();
    for raw in 2..2 + FILES as u32 {
        disk.create(raw).unwrap();
        disk.write(raw, UNIT as u64, &[7; UNIT]).unwrap();
        disk.flush(raw).unwrap();
    }
    let rig = Rig::new(disk, PIECE, seed);
    rig.pool.scan(FILES).unwrap();
    assert_eq!(rig.pool.present(), [0, 1]);
    rig.trace.borrow_mut().cuts = Some(Vec::new());
    let whole = |asked: &mut Asked| rig.pool.serve(true, asked, usize::MAX, |_| Ok(()));
    assert_eq!(whole(&mut Asked(&[], &[5])), Ok(false));
    let cuts = rig.trace.borrow_mut().cuts.take().unwrap();
    let mut images = 0;
    for (crash, returned) in cuts
        .iter()
        .map(|cut| (cut, false))
        .chain([(&rig.disk.crash(), true)])
    {
        for image in crash_images(crash, (64, 0)) {
            images += 1;
            let found = Rig::new(Files::from_image(image), PIECE, Seed::Sound);
            found.pool.scan(FILES).unwrap();
            let held = found.pool.present().contains(&5);
            if held && found.pool.clone().len(5) != Ok(0) {
                return Err("a file handed out holds bytes of an earlier file");
            }
            if returned && !held {
                return Err("a file handed out is missing from a crash image");
            }
        }
    }
    Ok(images)
}

#[test]
fn a_file_handed_out_is_empty_and_in_every_crash_image() {
    let images = handed_out(Seed::Sound).unwrap();
    println!("pool hand-out: {images} images");
    assert!(images >= 8, "{images}");
}

#[test]
fn seeded_pool_that_hands_out_a_file_before_its_unit_is_flushed_is_refused() {
    let reason = "a file handed out is missing from a crash image";
    assert_eq!(handed_out(Seed::UnflushedUnit), Err(reason));
}

#[test]
fn seeded_pool_that_writes_a_unit_before_the_old_bytes_are_flushed_away_is_refused() {
    let reason = "a file handed out holds bytes of an earlier file";
    assert_eq!(handed_out(Seed::UnitOverStaleBytes), Err(reason));
}

/// One bit flipped in a flushed unit. The unit of the live log no longer verifies, so the
/// log is missing and the open is refused without a change. The unit of a file asked for
/// ahead no longer verifies, so its pool file is free and the store opens whole.
fn flipped_units(seed: Seed) -> Result<usize, String> {
    let rig = Rig::new(Files::default(), PIECE, Seed::Sound);
    let mut store = rig.open(1).unwrap();
    store.commit(&put(1), Durability::Strict).unwrap();
    assert_eq!(store.store.needed(), [3, 4]);
    drop(store);
    let crash = rig.disk.crash();
    let mut images = 0;
    for (raw, at, bit) in [3, 2].into_iter().flat_map(|raw| {
        (0..22)
            .chain([UNIT as u64 - 1])
            .flat_map(move |at| (0..8).map(move |bit| (raw, at, bit)))
    }) {
        images += 1;
        let image = crash.flipped(raw, at, bit).unwrap().resolve("-").unwrap();
        let attempt = Rig::new(Files::from_image(image), PIECE, seed);
        let before = attempt.disk.crash();
        match attempt.open(2) {
            Ok(store) if raw == 3 && rows(&store) == [(vec![1], vec![1])] => {}
            Err(failure)
                if raw == 2
                    && attempt.disk.crash() == before
                    && matches!(failure.refusal, Refusal::CannotRecover(_)) => {}
            Ok(_) => {
                return Err(format!(
                    "a damaged unit was read: file {raw} byte {at} bit {bit}"
                ))
            }
            Err(failure) => {
                return Err(format!(
                    "a damaged unit was trusted: file {raw} byte {at} bit {bit}: {}",
                    failure.refusal
                ))
            }
        }
    }
    Ok(images)
}

#[test]
fn a_flipped_bit_in_a_unit_is_never_trusted() {
    assert_eq!(flipped_units(Seed::Sound), Ok(2 * 23 * 8));
}

#[test]
fn seeded_pool_that_trusts_a_unit_whose_checksum_fails_is_refused() {
    let finding = flipped_units(Seed::UncheckedUnit).unwrap_err();
    println!("{finding}");
    // The first damage it trusts is to the layout number, which it then reads.
    assert_eq!(
        finding,
        "a damaged unit was trusted: file 3 byte 8 bit 0: store format 0 is unsupported; use a compatible build"
    );
}

/// A writer whose host owes it a file is superseded. Its next commit is refused, and its
/// host prepares nothing: the pool file it would take is one the second writer may hold.
fn superseded_host(seed: Seed) -> Result<(), &'static str> {
    let control = Rig::new(Files::default(), PIECE, Seed::Sound);
    let whole = exact_store_web::WebDirectory::new(control.clone());
    drop(control.pool.open(&whole, FILES, 1, usize::MAX).unwrap());
    let (call, ..) = *control.trace.borrow().writes.last().unwrap();
    let disk = Files::default();
    disk.fail_at(
        call as usize,
        FileRefusal::Host("the hand-out of file 4 was refused".into()),
    );
    let first = Rig::new(disk.clone(), PIECE, seed);
    let directory = exact_store_web::WebDirectory::new(first.clone());
    let opened = first.pool.open(&directory, FILES, 1, usize::MAX);
    let (mut stale, served, _) = opened.map_err(|_| "open")?;
    assert!(served.is_err() && first.pool.present() == [0, 1, 2, 3]);
    let mut second = Rig::new(disk.clone(), PIECE, Seed::Sound)
        .open(2)
        .map_err(|_| "takeover")?;
    second.commit(&put(2), Durability::Strict).unwrap();
    let before = disk.crash();
    let refused = stale.commit(&put(9), Durability::Strict);
    assert!(matches!(
        refused,
        Err(Refusal::Superseded {
            requested: 1,
            recorded: 2
        })
    ));
    let _ = first.serve(refused.is_ok(), &mut stale, usize::MAX, |_| Ok(()));
    if disk.crash() != before {
        return Err("a superseded writer's host prepared a file");
    }
    drop((stale, second));
    let image = disk.crash().resolve("-").unwrap();
    assert_eq!(
        reopened(&image, Seed::Sound, 3).unwrap(),
        [(vec![2], vec![2])]
    );
    Ok(())
}

/// A superseded writer's maintenance. A call that owes no work makes no writer check and
/// no file call, so the host makes the check before it serves the request it still owes,
/// and serves nothing. A rewrite slice makes the check before it writes.
fn superseded_maintenance(seed: Seed) -> Result<(), &'static str> {
    let control = Rig::new(Files::default(), PIECE, Seed::Sound);
    let whole = exact_store_web::WebDirectory::new(control.clone());
    drop(control.pool.open(&whole, FILES, 1, usize::MAX).unwrap());
    let (call, ..) = *control.trace.borrow().writes.last().unwrap();
    let disk = Files::default();
    disk.fail_at(call as usize, FileRefusal::Host("refused".into()));
    let first = Rig::new(disk.clone(), PIECE, seed);
    let directory = exact_store_web::WebDirectory::new(first.clone());
    let opened = first.pool.open(&directory, FILES, 1, usize::MAX);
    let (mut stale, served, _) = opened.map_err(|_| "open")?;
    assert!(served.is_err() && first.pool.present() == [0, 1, 2, 3]);
    let second = Rig::new(disk.clone(), PIECE, Seed::Sound);
    let mut live = second.open(2).map_err(|_| "takeover")?;
    live.commit(&put(2), Durability::Strict).unwrap();
    let before = (disk.crash(), first.calls());
    assert_eq!(stale.maintain(), Ok(false));
    assert_eq!(
        first.calls(),
        before.1,
        "an idle maintenance call made a file call"
    );
    let served = first.serve(true, &mut stale, usize::MAX, WebStore::claim);
    if disk.crash() != before.0 {
        return Err("a superseded writer's host served a request after idle maintenance");
    }
    assert!(matches!(served, Err(Refusal::Superseded { .. })));
    drop((stale, live));

    // The first writer is in a rewrite when the second takes over and finishes its own.
    let disk = Files::default();
    let first = Rig::new(disk.clone(), 2 * UNIT, Seed::Sound);
    let mut stale = first.open_in(&first.rewriting(1200), 1).unwrap();
    let rows = (1..=8).map(|key| Operation::Put(vec![key], vec![key; 700]));
    stale
        .commit(&Batch::new(rows).unwrap(), Durability::Strict)
        .unwrap();
    while first.trace.borrow().manifest_logs != 2 {
        assert_eq!(stale.maintain(), Ok(true));
    }
    // Slices until one writes its whole budget, so the next goes on with the same block.
    while first.trace.borrow().writes.last().unwrap().3 != 1200 {
        assert_eq!(stale.maintain(), Ok(true));
    }
    let second = Rig::new(disk.clone(), 2 * UNIT, Seed::Sound);
    let mut live = second.open_in(&second.rewriting(1200), 2).unwrap();
    while live.maintain().unwrap() {}
    let before = disk.crash();
    let slice = stale.store.maintain();
    if disk.crash() != before {
        return Err("a superseded writer's rewrite slice wrote a file");
    }
    assert!(
        matches!(slice, Err(Refusal::Superseded { .. })),
        "{slice:?}"
    );
    drop((stale, live));
    let image = disk.crash().resolve("-").unwrap();
    assert_eq!(reopened(&image, Seed::Sound, 3).unwrap().len(), 8);
    Ok(())
}

#[test]
fn a_superseded_writers_maintenance_writes_and_serves_nothing() {
    assert_eq!(superseded_maintenance(Seed::Sound), Ok(()));
}

#[test]
fn seeded_host_that_serves_after_maintenance_without_the_writer_check_is_refused() {
    assert_eq!(
        superseded_maintenance(Seed::Unchecked),
        Err("a superseded writer's host served a request after idle maintenance")
    );
}

#[test]
fn a_superseded_writers_host_prepares_no_file() {
    assert_eq!(superseded_host(Seed::Sound), Ok(()));
}

#[test]
fn seeded_host_that_prepares_a_file_without_the_claim_is_refused() {
    assert_eq!(
        superseded_host(Seed::Unclaimed),
        Err("a superseded writer's host prepared a file")
    );
}

#[test]
fn two_pool_files_holding_one_number_refuse_the_open_without_a_change() {
    let rig = Rig::new(Files::default(), PIECE, Seed::Sound);
    drop(rig.settled(1).unwrap());
    let mut image = rig.disk.crash().resolve("-").unwrap();
    image.insert(6, image[&3].clone());
    let copy = Rig::new(Files::from_image(image), PIECE, Seed::Sound);
    let before = copy.disk.crash();
    let refusal = copy.open(1).err().unwrap().refusal;
    assert_eq!(
        refusal,
        Refusal::CannotRecover("two pool files hold one file number".into())
    );
    assert_eq!(copy.destroy(), Err(refusal));
    assert_eq!(copy.disk.crash(), before);
}

/// A unit written out from the text of LLP 1172.026.004.000 §1, with its own CRC-32C.
fn text_unit(layout: u32, number: u32) -> [u8; UNIT] {
    let mut unit = [0; UNIT];
    unit[..8].copy_from_slice(&[0x45, 0x78, 0x50, 0x46, 0x0d, 0x0a, 0x1a, 0x00]);
    unit[8..12].copy_from_slice(&layout.to_le_bytes());
    unit[12..16].copy_from_slice(&number.to_le_bytes());
    let mut crc = u32::MAX;
    for &byte in &unit[..16] {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0x82f6_3b78
            } else {
                crc >> 1
            };
        }
    }
    unit[16..20].copy_from_slice(&(!crc).to_le_bytes());
    unit
}

fn with_unit(unit: &[u8]) -> Rig {
    let mut disk = Files::default();
    disk.create(4).unwrap();
    disk.write(4, 0, unit).unwrap();
    disk.write(4, UNIT as u64, b"bytes").unwrap();
    disk.flush(4).unwrap();
    Rig::new(disk, PIECE, Seed::Sound)
}

#[test]
fn a_unit_is_read_as_the_text_lays_it_out() {
    let rig = with_unit(&text_unit(1, 9));
    rig.pool.scan(FILES).unwrap();
    assert_eq!(rig.pool.present(), [0, 1, 9]);
    let mut bytes = [0; 5];
    rig.pool.clone().read(9, 0, &mut bytes).unwrap();
    assert_eq!((&bytes, rig.pool.clone().len(9)), (b"bytes", Ok(5)));
    // A number below 2 is a slot's and is held by no pool file.
    for number in [0, 1] {
        let rig = with_unit(&text_unit(1, number));
        rig.pool.scan(FILES).unwrap();
        assert_eq!(rig.pool.present(), [0, 1]);
    }
}

#[test]
fn a_unit_of_another_layout_refuses_the_open_without_a_change() {
    let rig = with_unit(&text_unit(2, 9));
    let before = rig.disk.crash();
    let refusal = rig.open(1).err().unwrap().refusal;
    assert_eq!(refusal, Refusal::UnsupportedFormat { version: 2 });
    assert_eq!(rig.destroy(), Err(refusal));
    assert_eq!(rig.disk.crash(), before);
}

/// The pool's work in raw file calls (W10). A numbered file call is one raw call of its
/// kind, whatever the store retains: a strict commit below backpressure is two lengths, two
/// reads, one write and one flush after 16 commits and after 128. A hand-out is one write
/// and one flush, a take-back one truncate and one flush, an inventory one length for each
/// pool file and one read for each that holds at least a unit, and requests already served
/// are no call. A pool file of 1 byte, and one of 4,095, is not read: it is free and not
/// known to be empty, so a hand-out empties it first.
/// A numbered file's length is no raw call, and an inventory allocates its two vectors
/// once each, over a pool that holds no file, two and eight.
fn counted(seed: Seed) -> Result<(), String> {
    let rig = Rig::new(Files::default(), PIECE, seed);
    let mut store = rig.open(1).unwrap();
    let mut per_commit = Vec::new();
    for commits in [16, 128] {
        for key in 0..commits {
            store.commit(&put(key as u8), Durability::Relaxed).unwrap();
        }
        let before = rig.calls();
        store.commit(&put(200), Durability::Strict).unwrap();
        let after = rig.calls();
        per_commit.push([
            after.lengths - before.lengths,
            after.reads - before.reads,
            after.writes - before.writes,
            after.trims - before.trims,
            after.flushes - before.flushes,
        ]);
    }
    if per_commit != [[2, 2, 1, 0, 1]; 2] {
        return Err(format!("a strict commit made {per_commit:?} raw calls"));
    }
    drop(store);
    let pool = Rig::new(Files::default(), PIECE, seed);
    let step = |finished: &[u32], needed: &[u32]| {
        let before = pool.calls();
        let mut asked = Asked(finished, needed);
        let served = pool.pool.serve(true, &mut asked, usize::MAX, |_| Ok(()));
        assert_eq!(served, Ok(false));
        let after = pool.calls();
        assert_eq!(after.lengths + after.reads, before.lengths + before.reads);
        [
            after.writes - before.writes,
            after.trims - before.trims,
            after.flushes - before.flushes,
        ]
    };
    let mut allocations = Vec::new();
    let mut inventory = |rig: &Rig, held: u64| {
        let (scanned, allocation, _) = crate::measure::measured(0, || rig.pool.scan(FILES));
        scanned.unwrap();
        let calls = rig.calls();
        assert_eq!(
            (calls.lengths, calls.reads, calls.total()),
            (FILES as u64, held, FILES as u64 + held)
        );
        allocations.push(allocation.calls);
    };
    inventory(&pool, 0);
    assert_eq!(step(&[], &[5, 6]), [2, 0, 2]);
    assert_eq!(step(&[], &[5, 6]), [0, 0, 0]);
    assert_eq!(step(&[5], &[6]), [0, 1, 1]);
    assert_eq!(step(&[5], &[7]), [1, 0, 1]);
    inventory(&Rig::new(pool.disk.clone(), PIECE, seed), 2);
    let before = pool.calls().lengths;
    let mut file = pool.pool.clone();
    assert_eq!(file.len(6), Ok(0));
    file.write(6, 0, &[1; 100]).unwrap();
    assert_eq!(file.len(6), Ok(100));
    file.truncate(6, 40).unwrap();
    assert_eq!(file.len(6), Ok(40));
    let asked = pool.calls().lengths - before;
    if asked != 0 {
        return Err(format!(
            "a numbered file's length asked its pool file {asked} times"
        ));
    }
    // A refused write leaves a length the pool does not know: it asks the file, once.
    // The first refusal is of a call number this check has not reached, and the second
    // of the call after it, a write that would have made the file 100 bytes.
    pool.disk.fail_at(4_096, FileRefusal::NoSpace);
    while file.write(6, 0, &[1]).is_ok() {}
    pool.disk.fail_at(4_097, FileRefusal::NoSpace);
    assert_eq!(file.write(6, 40, &[2; 60]), Err(FileRefusal::NoSpace));
    let before = pool.calls().lengths;
    let lengths = [file.len(6), file.len(6)];
    let asked = pool.calls().lengths - before;
    if lengths != [Ok(40), Ok(40)] || asked != 1 {
        return Err(format!(
            "after a refused write a numbered file's length was {lengths:?}, asked {asked} times"
        ));
    }
    assert_eq!(step(&[], &[20, 21, 22, 23, 24, 25]), [6, 0, 6]);
    inventory(&Rig::new(pool.disk.clone(), PIECE, seed), 8);
    let mut image = pool.disk.crash().resolve("-").unwrap();
    for (raw, bytes) in [(2 + 10, 1), (2 + 11, UNIT - 1)] {
        image.insert(raw, std::rc::Rc::new(vec![7; bytes]));
    }
    let short = Rig::new(Files::from_image(image), PIECE, seed);
    inventory(&short, 8);
    let (held, before) = (short.pool.present(), short.calls());
    let filled = short
        .pool
        .serve(true, &mut Asked(&[], &[40, 41, 42, 43]), 9, |_| Ok(()));
    let after = short.calls();
    // Two units in the empty files, then a truncate and a unit in each short one.
    let steps = [
        after.writes - before.writes,
        after.trims - before.trims,
        after.flushes - before.flushes,
    ];
    if (held.len(), filled.clone(), steps) != (10, Ok(false), [4, 2, 6]) {
        return Err(format!(
            "an inventory over two short pool files held {held:?}, and four hand-outs after it were {filled:?} in {steps:?}"
        ));
    }
    println!("an inventory over no file, two, eight and eight beside two short files: {allocations:?} allocations");
    if allocations.iter().any(|&count| count > 2) {
        return Err(format!("an inventory allocated {allocations:?} times"));
    }
    Ok(())
}

/// The lengths and reads of the manifest's slots in an open of a store of `commits`
/// strict commits.
fn slot_calls_of_an_open(seed: Seed, commits: u8) -> u64 {
    let rig = Rig::new(Files::default(), PIECE, Seed::Sound);
    let mut store = rig.open(1).unwrap();
    for commit in 0..commits {
        let row = Batch::new([Operation::Put(vec![commit; 40], vec![9; 300])]).unwrap();
        store.commit(&row, Durability::Strict).unwrap();
    }
    drop(store);
    let again = Rig::new(rig.disk.clone(), PIECE, seed);
    let _store = again.open(1).unwrap();
    let slots = again.trace.borrow().slots;
    slots
}

/// An open reads the manifests once (W10): the host's read finds the log to hand out and
/// the store opens from it, so the slots are read as many times after 16 commits as
/// after 128, and a pool that reads them again for the store is refused by the count.
#[test]
fn an_open_reads_the_manifests_once() {
    let sound = [16, 128].map(|commits| slot_calls_of_an_open(Seed::Sound, commits));
    let twice = slot_calls_of_an_open(Seed::ReadsManifestsTwice, 16);
    println!("slot lengths and reads in an open: {sound:?}, and {twice} where the manifests are read twice");
    // A length and a read of each slot.
    assert_eq!((sound, twice), ([4, 4], 8));
}

#[test]
fn the_pool_adds_no_file_call_to_a_numbered_file_call() {
    assert_eq!(counted(Seed::Sound), Ok(()));
}

#[test]
fn seeded_pool_that_makes_an_extra_call_is_refused() {
    let finding = counted(Seed::ExtraCall).unwrap_err();
    assert_eq!(
        finding,
        "a strict commit made [[2, 2, 1, 0, 1], [2, 2, 1, 0, 1]] raw calls"
            .replace("[2, 2, 1, 0, 1]", "[4, 2, 1, 0, 1]")
    );
}

#[test]
fn seeded_pool_that_asks_a_numbered_files_length_is_refused() {
    let finding = counted(Seed::AsksLength).unwrap_err();
    assert_eq!(
        finding,
        "a numbered file's length asked its pool file 3 times"
    );
}

#[test]
fn seeded_pool_that_grows_its_inventory_is_refused() {
    let finding = counted(Seed::GrowsInventory).unwrap_err();
    assert_eq!(finding, "an inventory allocated [6, 6, 6, 6] times");
}

#[test]
fn seeded_pool_that_trusts_a_length_after_a_refused_write_is_refused() {
    let finding = counted(Seed::TrustsLength).unwrap_err();
    assert_eq!(
        finding,
        "after a refused write a numbered file's length was [Ok(100), Ok(100)], asked 0 times"
    );
}

/// A write above the piece size reaches the raw file as pieces of at most that size that
/// meet only on unit boundaries, at 3 and at 24 units; a write at or under it is one call.
fn pieces(seed: Seed) -> Result<usize, String> {
    let piece = 2 * UNIT;
    let rig = Rig::new(Files::default(), piece, seed);
    rig.pool.scan(FILES).unwrap();
    let served = rig
        .pool
        .serve(true, &mut Asked(&[], &[2]), usize::MAX, |_| Ok(()));
    assert_eq!(served, Ok(false));
    let mut file = rig.pool.clone();
    let mut calls = 0;
    for (at, length) in [
        (0, piece),
        (100, piece),
        (4000, 3 * UNIT),
        (4190, 24 * UNIT),
        (UNIT, piece + 1),
    ] {
        let bytes: Vec<u8> = (0..length).map(|byte| (byte % 251) as u8).collect();
        let start = rig.trace.borrow().writes.len();
        file.write(2, at as u64, &bytes).unwrap();
        let issued = rig.trace.borrow().writes[start..].to_vec();
        let mut next = (at + UNIT) as u64;
        for (index, &(_, raw, offset, count)) in issued.iter().enumerate() {
            if raw != 2 || offset != next || count > piece || count == 0 {
                return Err(format!("write of {length} at {at} issued {issued:?}"));
            }
            if index > 0 && offset % UNIT as u64 != 0 {
                return Err(format!(
                    "two pieces of one write meet inside a unit at {offset}"
                ));
            }
            next += count as u64;
        }
        let whole = if length > piece {
            1 + (length - (piece - at % UNIT)).div_ceil(piece)
        } else {
            1
        };
        if next != (at + UNIT + length) as u64 || issued.len() != whole {
            return Err(format!("write of {length} at {at} issued {issued:?}"));
        }
        let mut read = vec![0; length];
        file.read(2, at as u64, &mut read).unwrap();
        assert_eq!(read, bytes);
        calls += issued.len();
    }
    Ok(calls)
}

#[test]
fn a_large_write_is_issued_in_pieces_that_meet_on_unit_boundaries() {
    assert_eq!(pieces(Seed::Sound), Ok(1 + 1 + 2 + 13 + 2));
}

#[test]
fn seeded_pool_that_cuts_a_write_inside_a_unit_is_refused() {
    let finding = pieces(Seed::UnalignedPieces).unwrap_err();
    assert_eq!(
        finding,
        "two pieces of one write meet inside a unit at 16288"
    );
}

/// The pool makes no name after the first open. With no pool file free a hand-out is
/// answered busy and makes no file call, and it goes through once a file is taken back.
#[test]
fn a_hand_out_at_the_bound_is_busy_until_a_file_is_taken_back() {
    let rig = Rig::new(Files::default(), PIECE, Seed::Sound);
    rig.pool.scan(FILES).unwrap();
    let numbers: Vec<u32> = (2..3 + FILES as u32).collect();
    let whole = |asked: &mut Asked| rig.pool.serve(true, asked, usize::MAX, |_| Ok(()));
    assert_eq!(whole(&mut Asked(&[], &numbers)), Err(Refusal::Busy));
    assert_eq!(rig.pool.present().len(), 2 + FILES);
    let calls = rig.calls();
    assert_eq!(whole(&mut Asked(&[], &numbers)), Err(Refusal::Busy));
    assert_eq!(rig.calls(), calls);
    assert_eq!(whole(&mut Asked(&[2], &numbers[1..])), Ok(false));
    let held: BTreeSet<u32> = rig.pool.present().into_iter().collect();
    assert_eq!(held, (0..2).chain(3..3 + FILES as u32).collect());
    assert_eq!(rig.disk.present().len(), FILES);
}

/// Strict commits and the maintenance they ask for on a host that holds `limit` bytes
/// across its fourteen names and charges every one, a pool file's unit included, as a browser
/// does. It states `stated` as its allowance. Returns the commits admitted before the
/// store answers full.
fn charged(limit: u64, stated: u64) -> Result<u32, String> {
    let rig = Rig::new(Files::default(), PIECE, Seed::Sound);
    rig.trace.borrow_mut().limit = Some(limit);
    rig.allowance.set(Some(stated));
    rig.retried.set(Some(0));
    let met = |call: &str| match rig.trace.borrow().over {
        0 => Ok(()),
        _ => Err(format!("{call} the store admitted met the host's limit")),
    };
    let mut store = rig.open_in(&rig.rewriting(4096), 1);
    met("an open")?;
    let store = store.as_mut().map_err(|error| format!("open: {error:?}"))?;
    for (admitted, key) in (0..=u8::MAX).enumerate() {
        let row = Operation::Put(vec![key], vec![key; 600]);
        let batch = Batch::new([row]).unwrap();
        for attempt in 0.. {
            let result = store.commit(&batch, Durability::Strict);
            met("a commit")?;
            match result {
                Ok(()) => break,
                Err(Refusal::Full) => return Ok(admitted as u32),
                Err(Refusal::Busy) if attempt < 8 => {}
                Err(refusal) => return Err(format!("a commit was refused: {refusal:?}")),
            }
            for _ in 0..1_000 {
                let more = store.maintain();
                met("a maintenance call")?;
                if !more.map_err(|refusal| format!("maintenance: {refusal:?}"))? {
                    break;
                }
            }
        }
    }
    Err("the store never answered full".into())
}

/// The allowance leaves out the unit of every pool file (LLP 1172.026.004 §5), so on a host
/// that charges raw bytes no call the store admits meets the host's limit, whatever the
/// limit. The module states the host's figure less twelve units.
#[test]
fn no_admitted_call_meets_the_limit_of_a_host_that_charges_raw_bytes() {
    let units = (FILES * UNIT) as u64;
    let mut admitted = 0;
    for limit in (60_000..200_000).step_by(1_000) {
        admitted += charged(limit, limit - units).unwrap();
    }
    println!("pool on a host that charges raw bytes: 140 limits, {admitted} commits admitted");
    assert!(admitted > 5_000, "{admitted} commits admitted");
}

#[test]
fn seeded_host_that_states_its_raw_limit_as_the_allowance_is_refused() {
    let finding = (60_000..200_000)
        .step_by(1_000)
        .find_map(|limit| charged(limit, limit).err());
    println!("pool on a host that states its raw limit: {finding:?}");
    let expected = "the store admitted met the host's limit";
    assert!(
        finding
            .as_deref()
            .is_some_and(|found| found.ends_with(expected)),
        "{finding:?}"
    );
}

/// The browser's least figures (LLP 1172.026.004 §5): the engine's and the pool's units.
/// A host that holds 66,458 bytes admits a strict row of 300 bytes under a 40-byte key and
/// one that holds a byte less does not, and the store emptied again is 4,412 numbered
/// bytes and one unit for each of the four files it holds.
#[test]
fn the_least_host_that_admits_a_put_holds_the_engines_figure_and_twelve_units() {
    let units = (FILES * UNIT) as u64;
    let row = Batch::new([Operation::Put(vec![7; 40], vec![9; 300])]).unwrap();
    let put = |limit: u64| {
        let rig = Rig::new(Files::default(), PIECE, Seed::Sound);
        rig.trace.borrow_mut().limit = Some(limit);
        rig.allowance.set(Some(limit - units));
        let mut store = rig.open_in(&rig.rewriting(4096), 1).unwrap();
        let result = store.commit(&row, Durability::Strict);
        (rig, store, result)
    };
    assert_eq!(put(17_306 + units - 1).2, Err(Refusal::Full));
    let (rig, mut store, result) = put(17_306 + units);
    assert_eq!(result, Ok(()));
    let delete = Batch::new([Operation::Delete(vec![7; 40])]).unwrap();
    assert_eq!(store.commit(&delete, Durability::Strict), Ok(()));
    while store.maintain().unwrap() {}
    let mut disk = rig.disk.clone();
    let held: u64 = disk
        .present()
        .into_iter()
        .map(|file| disk.len(file).unwrap())
        .sum();
    assert_eq!(
        (rig.trace.borrow().over, held),
        (0, 4_524 + 4 * UNIT as u64)
    );
}

/// When neither manifest slot is valid and a pool file holds a nonempty numbered file,
/// `Pool::open` must refuse as `CannotRecover` without writing, truncating, or flushing any
/// pool file (empty or stale). The same holds for a valid reservation manifest opened below
/// its recorded epoch.
#[test]
fn damaged_manifestless_or_superseded_open_leaves_pool_files_untouched() {
    // Case A: torn/empty manifests, p0 holds nonempty file 3, p1..p11 empty.
    let mut disk = Files::default();
    disk.create(0).unwrap();
    disk.create(1).unwrap();
    disk.create(2).unwrap();
    disk.write(2, 0, &text_unit(1, 3)).unwrap();
    disk.write(2, UNIT as u64, &[0x11; 16]).unwrap();
    disk.flush(2).unwrap();
    let image_a = disk.crash().resolve("-").unwrap();
    let attempt = Rig::new(Files::from_image(image_a), PIECE, Seed::Sound);
    let before = attempt.disk.crash();
    let refused = attempt.open(1).err().expect("expected CannotRecover");
    assert!(
        matches!(refused.refusal, Refusal::CannotRecover(_)),
        "{refused:?}"
    );
    assert_eq!(attempt.disk.crash(), before);
    let calls = attempt.calls();
    assert_eq!((calls.writes, calls.trims, calls.flushes), (0, 0, 0));

    // Case B: p0..p10 hold nonempty files 3..13 and p11 holds stale bytes.
    let mut disk = Files::default();
    disk.create(0).unwrap();
    disk.create(1).unwrap();
    for slot in 0..FILES - 1 {
        let raw = 2 + slot as u32;
        disk.create(raw).unwrap();
        disk.write(raw, 0, &text_unit(1, 3 + slot as u32)).unwrap();
        disk.write(raw, UNIT as u64, &[0x22; 16]).unwrap();
        disk.flush(raw).unwrap();
    }
    let stale_raw = 2 + (FILES - 1) as u32;
    disk.create(stale_raw).unwrap();
    disk.write(stale_raw, 0, &[0xAA; 100]).unwrap();
    disk.flush(stale_raw).unwrap();
    let image_b = disk.crash().resolve("-").unwrap();
    let attempt = Rig::new(Files::from_image(image_b), PIECE, Seed::Sound);
    let before = attempt.disk.crash();
    let refused = attempt.open(1).err().expect("expected CannotRecover");
    assert!(
        matches!(refused.refusal, Refusal::CannotRecover(_)),
        "{refused:?}"
    );
    assert_eq!(attempt.disk.crash(), before);
    let calls = attempt.calls();
    assert_eq!((calls.writes, calls.trims, calls.flushes), (0, 0, 0));

    // Case C: valid reservation manifest (log = None, epoch = 5, next = 5) opened at epoch 2.
    let mut slot = Vec::from(*b"ExBS\r\n\x1a\0\x01\0\x01\0");
    let hdr_crc = crc32c(&slot);
    slot.extend(hdr_crc.to_le_bytes());
    slot.extend(1u64.to_le_bytes()); // generation
    slot.extend(5u64.to_le_bytes()); // epoch
    slot.extend(5u32.to_le_bytes()); // next (reserves file 4)
    slot.extend(0u32.to_le_bytes()); // 0 runs
    slot.extend(0u32.to_le_bytes()); // 0 logs (reservation)
    slot.extend(1u64.to_le_bytes()); // first = 1 (not destroyed)
    let body_crc = crc32c(&slot);
    slot.extend(body_crc.to_le_bytes());
    slot.resize(184, 0);
    let mut disk = Files::default();
    disk.create(0).unwrap();
    disk.write(0, 0, &slot).unwrap();
    disk.flush(0).unwrap();
    disk.create(1).unwrap();
    disk.create(2).unwrap();
    disk.write(2, 0, &text_unit(1, 3)).unwrap();
    disk.write(2, UNIT as u64, &[0x33; 16]).unwrap();
    disk.flush(2).unwrap();
    let image_c = disk.crash().resolve("-").unwrap();
    let attempt = Rig::new(Files::from_image(image_c), PIECE, Seed::Sound);
    let before = attempt.disk.crash();
    let refused = attempt.open(2).err().expect("expected Superseded");
    assert_eq!(
        refused.refusal,
        Refusal::Superseded {
            requested: 2,
            recorded: 5
        }
    );
    assert_eq!(attempt.disk.crash(), before);
    let calls = attempt.calls();
    assert_eq!((calls.writes, calls.trims, calls.flushes), (0, 0, 0));
}

fn crc32c(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0x82f6_3b78 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}
