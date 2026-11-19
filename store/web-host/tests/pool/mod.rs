//! The pool under the crash model of LLP 1172.026.004.000 §2: the store's schedules driven
//! through the pool over the faulting disk, and one seeded pool refused by each check.
use crate::pool;
use exact_store_api::{Batch, Bound, Durability, Operation, Range, Refusal, Store};
use exact_store_faults::{
    explore, Durability as CrashDurability, Edit, Files, Image, Limits, OpenError, Report, Rows,
    Rule, Step, Subject,
};
use exact_store_files::{FileInventory, FileLayer, FileRequests, Refusal as FileRefusal};
use pool::{Seed, FILES, PIECE, UNIT};
use rig::{Rig, Served};
use std::collections::BTreeSet;

#[allow(dead_code)]
#[path = "../../../web/tests/checks/crash_schedules.rs"]
mod crash_schedules;
mod rig;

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

const SEEDS: [Seed; 9] = [
    Seed::Sound,
    Seed::UnflushedUnit,
    Seed::UnitOverStaleBytes,
    Seed::FreedByUnit,
    Seed::UncheckedUnit,
    Seed::ReusesHeld,
    Seed::Unclaimed,
    Seed::ExtraCall,
    Seed::UnalignedPieces,
];

/// The explorer's subject: the store over a pool whose large writes are cut into pieces of
/// `PIECES` units, so a commit of a few units is explored as several raw writes.
struct Pooled<const SEED: usize, const PIECES: usize>(Served);

impl<const SEED: usize, const PIECES: usize> Subject for Pooled<SEED, PIECES> {
    fn open(files: Files, epoch: u64) -> Result<Self, OpenError> {
        let rig = Rig::new(files, PIECES * UNIT, SEEDS[SEED]);
        let store = rig.open(epoch).map_err(|failure| {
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
}

#[test]
fn seeded_pool_that_reuses_a_held_file_is_refused() {
    let finding = explored::<5, 2>(1, LIMITS).expect_err("the explorer accepted the seed");
    println!("{finding}");
    assert_eq!(finding.rule, Rule::Refusal);
}

/// Each manifest slot of an image, read as LLP 1172.026.004.000 §6 lays it out: the files
/// the newer one names, and the log it reserves when it names none.
fn named(image: &Image) -> (BTreeSet<u32>, u32) {
    let word = |bytes: &[u8], at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let slot = [0, 1]
        .into_iter()
        .filter_map(|slot| image.get(&slot).filter(|bytes| bytes.len() == 132))
        .max_by_key(|bytes| u64::from_le_bytes(bytes[16..24].try_into().unwrap()))
        .expect("an open store has a manifest");
    let logs = word(slot, 52) as usize;
    let mut files: BTreeSet<u32> = (0..logs).map(|log| word(slot, 56 + 4 * log)).collect();
    files.extend((word(slot, 36) != 0).then(|| word(slot, 36)));
    if logs == 0 {
        files.insert(word(slot, 32) - 1);
    }
    (files, word(slot, 36))
}

/// Opens a crash image as a new worker would and returns its rows. The inventory after
/// the open is the files the manifest names and the files the store asked for, and no other.
fn reopened(image: &Image, seed: Seed, epoch: u64) -> Result<Rows, String> {
    let rig = Rig::new(Files::from_image(image.clone()), PIECE, seed);
    let store = rig
        .open(epoch)
        .map_err(|failure| failure.refusal.to_string())?;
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
    Ok(rows(&store))
}

fn crash_images(crash: &exact_store_faults::Crash, search: (usize, usize)) -> Vec<Image> {
    crash
        .states(17, search.0, search.1)
        .images
        .into_keys()
        .collect()
}

struct Cycle {
    cuts: usize,
    images: usize,
    distinct: usize,
    held: usize,
    calls: Vec<usize>,
}

/// The store's maintenance schedule (commits, a freeze, a rewrite in slices, a publish and
/// a reclaim, with commits between) through the pool. Every raw file call of the store and
/// of the pool's own steps is a crash point, and `fail_at` refuses one of them for space.
fn cycle(
    source: &Image,
    seed: Seed,
    fail_at: Option<usize>,
    seen: &mut BTreeSet<Image>,
) -> Result<Cycle, String> {
    let rig = Rig::new(Files::from_image(source.clone()), 2 * UNIT, seed);
    if let Some(call) = fail_at {
        rig.disk.fail_at(call, FileRefusal::NoSpace);
    }
    let store = match rig.open_in(&rig.rewriting(1200), 1) {
        Ok(store) => store,
        Err(failure) if fail_at.is_some() => {
            assert_eq!(failure.refusal, Refusal::Full);
            for image in crash_images(&rig.disk.crash(), (1, 0)) {
                reopened(&image, seed, 1)?;
            }
            return Ok(Cycle {
                cuts: 0,
                images: 0,
                distinct: 0,
                held: 0,
                calls: Vec::new(),
            });
        }
        Err(failure) => return Err(failure.refusal.to_string()),
    };
    rig.trace.borrow_mut().cuts = Some(Vec::new());
    let (_, old_run) = named(source);
    let search = if fail_at.is_some() { (1, 0) } else { (12, 3) };
    let mut report = Cycle {
        cuts: 0,
        images: 0,
        distinct: 0,
        held: 0,
        calls: Vec::new(),
    };
    crash_schedules::maintenance_cycle(
        &rig.disk,
        store,
        fail_at.is_some(),
        (),
        |store| {
            rig.trace.borrow_mut().cuts.as_mut().unwrap().clear();
            let before = rig.calls().total() as usize;
            let result = store.maintain();
            let mut trace = rig.trace.borrow_mut();
            crash_schedules::Slice {
                phase: (),
                before,
                cuts: std::mem::take(trace.cuts.as_mut().unwrap()),
                result,
                reclaimed: store.store.finished().contains(&old_run),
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
    if fail_at.is_none() {
        taken_back_files_are_empty(&rig)?;
    }
    report.held = rig.held.get();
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

use exact_store_web::Options;

#[test]
fn every_maintenance_call_through_the_pool_can_crash_or_refuse() {
    let start = std::time::Instant::now();
    let source = run_source(Seed::Sound);
    let mut seen = BTreeSet::new();
    let whole = cycle(&source, Seed::Sound, None, &mut seen).unwrap();
    assert!(
        whole.cuts >= 80 && whole.distinct >= 200,
        "{} {}",
        whole.cuts,
        whole.distinct
    );
    assert!(whole.held <= FILES - 2, "{} files held at once", whole.held);
    let mut refused = 0;
    for &call in &whole.calls {
        refused += cycle(&source, Seed::Sound, Some(call), &mut seen)
            .unwrap()
            .images;
    }
    println!(
        "pool maintenance cycle: {} crash points, {} images, {} distinct, {} refused calls with {refused} images, at most {} files held, {:?}",
        whole.cuts, whole.images, whole.distinct, whole.calls.len(), whole.held, start.elapsed()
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
fn seeded_pool_that_frees_a_file_by_its_unit_is_refused() {
    let source = run_source(Seed::Sound);
    let finding = cycle(&source, Seed::FreedByUnit, None, &mut BTreeSet::new())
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
    assert_eq!(rig.pool.after(&Ok(()), &[], &[5]), Ok(0));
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
    drop(control.open(1).unwrap());
    let (call, ..) = *control.trace.borrow().writes.last().unwrap();
    let disk = Files::default();
    disk.fail_at(
        call as usize,
        FileRefusal::Host("the hand-out of file 4 was refused".into()),
    );
    let first = Rig::new(disk.clone(), PIECE, seed);
    let directory = exact_store_web::WebDirectory::new(first.clone());
    let (mut stale, served) = first.pool.open(&directory, FILES, 1).map_err(|_| "open")?;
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
    let _ = first.pool.after(&refused, stale.finished(), stale.needed());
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
    drop(rig.open(1).unwrap());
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
/// pool file and one read for each that holds bytes, and requests already served are no call.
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
        assert_eq!(pool.pool.after(&Ok(()), finished, needed), Ok(0));
        let after = pool.calls();
        assert_eq!(after.lengths + after.reads, before.lengths + before.reads);
        [
            after.writes - before.writes,
            after.trims - before.trims,
            after.flushes - before.flushes,
        ]
    };
    pool.pool.scan(FILES).unwrap();
    assert_eq!(pool.calls().total(), FILES as u64);
    assert_eq!(step(&[], &[5, 6]), [2, 0, 2]);
    assert_eq!(step(&[], &[5, 6]), [0, 0, 0]);
    assert_eq!(step(&[5], &[6]), [0, 1, 1]);
    assert_eq!(step(&[5], &[7]), [1, 0, 1]);
    let again = Rig::new(pool.disk.clone(), PIECE, seed);
    again.pool.scan(FILES).unwrap();
    let calls = again.calls();
    assert_eq!(
        (calls.lengths, calls.reads, calls.total()),
        (FILES as u64, 2, FILES as u64 + 2)
    );
    Ok(())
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

/// A write above the piece size reaches the raw file as pieces of at most that size that
/// meet only on unit boundaries, at 3 and at 24 units; a write at or under it is one call.
fn pieces(seed: Seed) -> Result<usize, String> {
    let piece = 2 * UNIT;
    let rig = Rig::new(Files::default(), piece, seed);
    rig.pool.scan(FILES).unwrap();
    assert_eq!(rig.pool.after(&Ok(()), &[], &[2]), Ok(0));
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

#[test]
fn a_pool_that_is_too_small_says_so_and_takes_one_more_file() {
    let rig = Rig::new(Files::default(), PIECE, Seed::Sound);
    rig.pool.scan(FILES).unwrap();
    let numbers: Vec<u32> = (2..3 + FILES as u32).collect();
    assert_eq!(rig.pool.after(&Ok(()), &[], &numbers), Ok(1));
    assert_eq!(rig.pool.present().len(), 2 + FILES);
    rig.pool.scan(FILES + 1).unwrap();
    assert_eq!(rig.pool.after(&Ok(()), &[], &numbers), Ok(0));
    assert_eq!(rig.pool.present().len(), 3 + FILES);
}
