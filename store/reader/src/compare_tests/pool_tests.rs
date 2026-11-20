//! The reader reads a browser host's pool of files, LLP 1172.026.004.000 §1.
//!
//! The reader's library is at its ceiling, so the unwrapping is here. It is written from
//! the text and shares no code with the pool. The pool it is compared with is the module's
//! own source, over the faulting disk.
use super::{compare, put, read, reader_files, rows};
use crate::{crc, Outcome};
use exact_store_api::{Batch, Durability, Operation, Refusal, Store};
use exact_store_faults::{explore, Files, Image, Limits, OpenError, Rows, Step, Subject};
use exact_store_files::{FileInventory, FileLayer, FileNumber, Refusal as FileRefusal};
use pool::{Seed, FILES, PIECE};
use rig::{Rig, Served};
use std::{
    collections::BTreeSet, format, println, rc::Rc, string::String, string::ToString, vec, vec::Vec,
};

#[allow(dead_code)]
#[path = "../../../web-host/src/pool.rs"]
mod pool;
#[allow(dead_code)]
#[path = "../../../web-host/tests/pool/rig.rs"]
mod rig;

const UNIT: usize = 4096;

#[derive(Debug, Eq, PartialEq)]
enum Refused {
    /// A unit that verifies declares a layout this reader does not read.
    Layout(u32),
    TwoHoldOneNumber,
}

/// §1: the numbered files a directory of fixed names holds. Files 0 and 1 are the slots.
/// File 2 + i is pool file `p<i>`, and holds a numbered file when its unit verifies. The
/// numbered file's bytes begin `skip` bytes in, which the text puts at one unit.
fn unwrap(names: &Image, skip: usize) -> Result<Image, Refused> {
    let mut numbered = Image::new();
    for (&name, bytes) in names {
        if name < 2 {
            numbered.insert(name, bytes.clone());
            continue;
        }
        if bytes.len() < UNIT
            || bytes[..8] != [0x45, 0x78, 0x50, 0x46, 0x0D, 0x0A, 0x1A, 0x00]
            || bytes[16..20] != crc(&bytes[..16]).to_le_bytes()
            || bytes[20..UNIT].iter().any(|&byte| byte != 0)
        {
            continue;
        }
        let field = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let (layout, number) = (field(8), field(12));
        if number < 2 {
            continue;
        }
        if layout != 1 {
            return Err(Refused::Layout(layout));
        }
        if numbered
            .insert(number, Rc::new(bytes[skip..].to_vec()))
            .is_some()
        {
            return Err(Refused::TwoHoldOneNumber);
        }
    }
    Ok(numbered)
}

#[derive(Debug, Default)]
struct Census {
    images: usize,
    runs: usize,
    debris: usize,
    refused: usize,
}

/// One image of the fixed names. The reader's unwrapping and the pool's inventory hold the
/// same numbered files with the same bytes, or refuse alike. The reader and the store then
/// agree on the numbered files as on any image, and the store opened through the pool reads
/// the reader's rows.
fn agree(
    names: &Image,
    seed: Seed,
    skip: usize,
    epoch: u64,
    census: &mut Census,
) -> Result<(), String> {
    let rig = Rig::new(Files::from_image(names.clone()), PIECE, seed);
    let numbered = match (unwrap(names, skip), rig.pool.scan(FILES)) {
        (Ok(numbered), Ok(())) => numbered,
        (Err(Refused::Layout(layout)), Err(Refusal::UnsupportedFormat { version }))
            if layout == version =>
        {
            census.refused += 1;
            return Ok(());
        }
        (Err(Refused::TwoHoldOneNumber), Err(Refusal::CannotRecover(_))) => {
            census.refused += 1;
            return Ok(());
        }
        (reader, pool) => {
            return Err(format!(
                "the reader unwraps {:?} and the pool reads {pool:?}",
                reader.map(|files| files.into_keys().collect::<Vec<_>>())
            ))
        }
    };
    let held: BTreeSet<FileNumber> = rig.pool.present().into_iter().collect();
    let mut wanted: BTreeSet<FileNumber> = numbered.keys().copied().collect();
    wanted.extend([0, 1]);
    if held != wanted {
        return Err(format!(
            "the pool holds {held:?} and the reader unwraps {wanted:?}"
        ));
    }
    let mut pool = rig.pool.clone();
    for (&number, bytes) in &numbered {
        let mut found = vec![0; pool.len(number).unwrap() as usize];
        if !found.is_empty() {
            pool.read(number, 0, &mut found).unwrap();
        }
        if found != **bytes {
            return Err(format!(
                "file {number} differs between the reader and the pool"
            ));
        }
    }
    compare(&numbered).map_err(|difference| format!("{difference:?}"))?;
    let reader = read(&reader_files(&numbered));
    census.images += 1;
    if let Outcome::Store(store) = &reader {
        census.runs += usize::from(!store.runs.is_empty());
        census.debris += usize::from(!store.debris.is_empty());
    }
    let wanted = match reader {
        Outcome::Store(store) => Some(store.rows),
        Outcome::New => Some(Vec::new()),
        _ => None,
    };
    match (rig.open(epoch), wanted) {
        (Ok(store), Some(wanted)) if rows(&store) == Ok(wanted.clone()) => Ok(()),
        (Ok(_), None) => Ok(()),
        (Err(failure), wanted)
            if wanted.is_none() || matches!(failure.refusal, Refusal::Superseded { .. }) =>
        {
            Ok(())
        }
        (Ok(_), Some(_)) => {
            Err("the store through the pool reads other rows than the reader".into())
        }
        (Err(failure), _) => Err(format!(
            "the reader reads a store the pool refuses: {}",
            failure.refusal
        )),
    }
}

/// Every crash image of the pool's own schedule: a first open, commits, and after each a
/// freeze, a rewrite in slices, a publish and a reclaim, then a destroy. Every raw file
/// call is a cut, the pool's writes, truncates and flushes among them.
fn schedule_images() -> BTreeSet<Image> {
    let rig = Rig::new(Files::default(), 2 * UNIT, Seed::Sound);
    rig.trace.borrow_mut().cuts = Some(Vec::new());
    let mut store = rig.open_in(&rig.rewriting(1200), 1).unwrap();
    for key in 0..6u8 {
        let durability = if key % 2 == 0 {
            Durability::Strict
        } else {
            Durability::Relaxed
        };
        let size = if key == 3 { 3 * UNIT } else { 700 };
        store
            .commit(&Batch::new([put(key, size)]).unwrap(), durability)
            .unwrap();
        while store.maintain().unwrap() {}
    }
    drop(store);
    rig.destroy().unwrap();
    assert_eq!(rig.short.get(), 0);
    let cuts = rig.trace.borrow_mut().cuts.take().unwrap();
    let mut images = BTreeSet::new();
    for cut in &cuts {
        images.extend(cut.states(17, 16, 4).images.into_keys());
    }
    images.insert(rig.disk.crash().resolve("-").unwrap());
    images
}

fn schedule(seed: Seed, skip: usize) -> Result<Census, String> {
    let mut census = Census::default();
    for image in schedule_images() {
        agree(&image, seed, skip, 1, &mut census)?;
    }
    Ok(census)
}

std::thread_local! {
    static EXPLORED: core::cell::RefCell<Census> = core::cell::RefCell::default();
}

/// The store's log scripts through the pool, each opened image compared first.
struct Pooled(Served);

impl Subject for Pooled {
    fn open(files: Files, epoch: u64) -> Result<Self, OpenError> {
        let mut names = files.crash().resolve("-").unwrap();
        let present = files.present();
        names.retain(|name, _| present.contains(name));
        let agreed =
            EXPLORED.with_borrow_mut(|census| agree(&names, Seed::Sound, UNIT, epoch, census));
        if let Err(difference) = agreed {
            std::eprintln!("reader comparison of a pool: {difference}");
            return Err(OpenError::File(FileRefusal::Host(
                "reader comparison failed".into(),
            )));
        }
        let rig = Rig::new(files, 2 * UNIT, Seed::Sound);
        // A worker left alone after its open, whose own calls have taken the pool steps the
        // open left: the explorer's rule is that a refused file call refuses its commit, and
        // a pool step refused in a commit's reply leaves the commit accepted.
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
        if exact_store_files::FileRequests::needed(&store.store).is_empty() {
            return Err(OpenError::Repair(FileRefusal::NoSpace));
        }
        Ok(Self(store))
    }

    fn commit(
        &mut self,
        durability: exact_store_faults::Durability,
        edits: &[exact_store_faults::Edit],
    ) -> Result<(), FileRefusal> {
        use exact_store_faults::{Durability as Crash, Edit};
        let batch = Batch::new(edits.iter().map(|edit| match edit {
            Edit::Put(key, value) => Operation::Put(key.clone(), value.clone()),
            Edit::Delete(key) => Operation::Delete(key.clone()),
        }))
        .unwrap();
        let durability = match durability {
            Crash::Relaxed => Durability::Relaxed,
            Crash::Strict => Durability::Strict,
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
        rows(&self.0).unwrap()
    }
}

#[test]
fn the_reader_and_the_pool_agree_on_the_pools_crash_images() {
    let start = std::time::Instant::now();
    let census = schedule(Seed::Sound, UNIT).unwrap();
    assert!(
        census.images >= 500 && census.runs >= 400 && census.debris >= 400,
        "{census:?}"
    );
    println!(
        "pool: {} images of the schedule, {} with a run and {} with debris, {:?}",
        census.images,
        census.runs,
        census.debris,
        start.elapsed()
    );
}

/// The store's first generated log script, which holds a second writer, through the pool.
/// Its name puts it in the reader's hourly run.
#[test]
#[ignore = "longer crash search"]
fn hourly_recovered_images_agree_through_the_pool() {
    let start = std::time::Instant::now();
    let (seed, mut script) = super::crash_schedules::log_scripts(1).next().unwrap();
    // The log is numbered file 2, which the pool holds one unit into raw file 2.
    for step in &mut script {
        if let Step::Corrupt { offset, .. } = step {
            *offset += UNIT as u64;
        }
    }
    let limits = Limits {
        exhaustive: 16,
        samples: 4,
    };
    let report = explore::<Pooled>(seed, &script, limits).unwrap();
    let opened = EXPLORED.take().images;
    assert!(opened >= 40_000, "{opened} images opened");
    println!(
        "pool: a log script with a second writer, {} images generated, {opened} opened and compared, {:?}",
        report.exhaustive_states + report.sampled_states,
        start.elapsed()
    );
}

/// An image of the fixed names with a store in it, and the raw file holding its log.
fn held_image() -> (Image, FileNumber) {
    let rig = Rig::new(Files::default(), PIECE, Seed::Sound);
    let mut store = rig.settled(1).unwrap();
    store
        .commit(&Batch::new([put(1, 9)]).unwrap(), Durability::Strict)
        .unwrap();
    drop(store);
    (rig.disk.crash().resolve("-").unwrap(), 2)
}

fn with_unit(change: impl FnOnce(&mut Vec<u8>)) -> (Image, FileNumber) {
    let (mut image, file) = held_image();
    let mut bytes = image[&file].as_ref().clone();
    change(&mut bytes);
    image.insert(file, Rc::new(bytes));
    (image, file)
}

#[test]
fn seeded_pool_that_trusts_a_damaged_unit_differs_from_the_reader() {
    let (image, _) = with_unit(|bytes| bytes[13] ^= 1);
    let mut census = Census::default();
    agree(&image, Seed::Sound, UNIT, 1, &mut census).unwrap();
    let difference = agree(&image, Seed::UncheckedUnit, UNIT, 1, &mut census).unwrap_err();
    assert!(
        difference == "the pool holds {0, 1, 3, 4, 258} and the reader unwraps {0, 1, 3, 4}",
        "{difference}"
    );
}

#[test]
fn seeded_unwrapping_that_keeps_the_unit_differs_from_the_pool() {
    assert_eq!(
        schedule(Seed::Sound, 0).unwrap_err(),
        "file 2 differs between the reader and the pool"
    );
}

#[test]
fn the_reader_and_the_pool_refuse_another_layout_and_one_number_held_twice() {
    let seal = |bytes: &mut Vec<u8>| {
        let sum = crc(&bytes[..16]).to_le_bytes();
        bytes[16..20].copy_from_slice(&sum);
    };
    let mut census = Census::default();
    let (image, _) = with_unit(|bytes| {
        bytes[8] = 2;
        seal(bytes);
    });
    assert_eq!(unwrap(&image, UNIT), Err(Refused::Layout(2)));
    agree(&image, Seed::Sound, UNIT, 1, &mut census).unwrap();
    let (mut image, file) = held_image();
    image.insert(file + 3, image[&file].clone());
    assert_eq!(unwrap(&image, UNIT), Err(Refused::TwoHoldOneNumber));
    agree(&image, Seed::Sound, UNIT, 1, &mut census).unwrap();
    assert_eq!(census.refused, 2);
}
