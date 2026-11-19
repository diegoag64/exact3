use super::{read, read_seeded, Outcome, Rule, Seed, Store as Recovered};
use exact_store_api::{Batch, Bound, Durability, Operation, Range, Refusal, Store, StoreDirectory};
use exact_store_faults::{
    explore, Crash, Durability as CrashDurability, Edit, Files, Image, Limits, OpenError, Rows,
    Subject,
};
use exact_store_files::{FileRequests, Refusal as FileRefusal};
use host_tests::{dir, Handles, Rig};
use std::{println, string::ToString, time::Instant, vec, vec::Vec};

#[allow(dead_code)]
#[path = "../../web/tests/checks/crash_schedules.rs"]
mod crash_schedules;
mod host_tests;
mod scenarios_tests;

const ALL: Range<'static> = Range {
    lo: Bound::Unbounded,
    hi: Bound::Unbounded,
    limit: usize::MAX,
    reverse: false,
};

fn rows(store: &impl Store) -> Result<Rows, Refusal> {
    let mut found = Vec::new();
    store.range(ALL, &mut |key, value| {
        found.push((key.to_vec(), value.to_vec()));
        true
    })?;
    Ok(found)
}

#[derive(Debug, Eq, PartialEq)]
enum Observed {
    Open(Outcome),
    RunReadRefused,
}

impl Observed {
    fn agrees(&self, outcome: &Outcome) -> bool {
        match (self, outcome) {
            (Self::RunReadRefused, Outcome::CannotRecover(Rule::RunBlock))
            | (
                Self::Open(Outcome::Unsupported { format: 1 }),
                Outcome::CannotRecover(Rule::ReservedLogCount),
            ) => true,
            (_, Outcome::CannotRecover(Rule::RunBlock)) => false,
            (Self::Open(expected), actual) => expected == actual,
            _ => false,
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
enum Difference {
    ReaderInput,
    StoreInput,
    Recovery { reader: Outcome, store: Observed },
}

fn refusal(refused: Refusal) -> Outcome {
    let rule = match refused {
        Refusal::NotAByteStore => return Outcome::NotAByteStore,
        Refusal::UnsupportedFormat { version } => {
            return Outcome::Unsupported {
                format: version.try_into().unwrap(),
            };
        }
        Refusal::CannotRecover(reason) => match reason.as_str() {
            "neither manifest identifies the files" => Rule::NoManifest,
            "manifest generations are tied" => Rule::Manifest,
            "required file bytes are missing" | "missing frozen log" => Rule::Missing,
            "incomplete file header"
            | "file header checksum failed"
            | "invalid file kind or tear unit"
            | "manifest names a file with a damaged run header"
            | "manifest names a file that is not a run" => Rule::Header,
            "invalid first log unit" => Rule::FirstUnit,
            "a surviving record proves that flushed log data is missing" => Rule::LostFlushed,
            "complete log record has invalid entries or continuation" => Rule::Entries,
            "complete log record does not follow its predecessor"
            | "frozen log starts at the wrong commit"
            | "live log starts at the wrong commit"
            | "frozen log has a rejected suffix" => Rule::Sequence,
            "run footer failed validation"
            | "run length differs from its manifest"
            | "run footer is missing"
            | "run maximum key length is invalid" => Rule::RunFooter,
            "run index checksum failed" | "run index failed validation" => Rule::RunIndex,
            "run block checksum failed"
            | "run block has an invalid entry"
            | "run block entries are out of bounds"
            | "run block is empty" => Rule::RunBlock,
            _ => panic!("unmapped store damage: {reason}"),
        },
        other => panic!("unexpected store refusal for an image: {other:?}"),
    };
    Outcome::CannotRecover(rule)
}

fn observe(original: &Image, image: &Image) -> Result<Observed, Difference> {
    // Start at zero. Each refusal exposes the epoch the store found before repair.
    let mut epoch = 0;
    loop {
        let rig = Rig::new(Files::from_image(image.clone()));
        if rig.image() != *original {
            return Err(Difference::StoreInput);
        }
        let directory = rig.directory();
        let reserved = rig.prepare().ok().flatten();
        let before = rig.disk.crash();
        let mut store = match directory.open(dir(), epoch) {
            Ok(store) => store,
            Err(Refusal::Superseded { recorded, .. }) => {
                assert_eq!(rig.disk.crash(), before, "a fenced open changed the files");
                assert!(recorded > epoch);
                epoch = recorded;
                continue;
            }
            Err(error) => {
                assert_eq!(
                    rig.disk.crash(),
                    before,
                    "a format refusal changed the files"
                );
                return Ok(Observed::Open(refusal(error)));
            }
        };
        let (run, logs, new) = {
            let trace = rig.trace.borrow();
            let run = trace
                .heads
                .iter()
                .find_map(|&(file, kind)| (kind == 3).then_some(file));
            let logs = trace
                .heads
                .iter()
                .filter_map(|&(file, kind)| (kind == 2 && reserved.is_none()).then_some(file))
                .collect();
            (run, logs, trace.manifests.first() == Some(&1))
        };
        let mut debris = store.finished().to_vec();
        debris.sort_unstable();
        let before_range = rig.disk.crash();
        let rows = match rows(&store) {
            Ok(rows) => rows,
            Err(error) => {
                assert_eq!(refusal(error), Outcome::CannotRecover(Rule::RunBlock));
                assert_eq!(rig.disk.crash(), before_range);
                return Ok(Observed::RunReadRefused);
            }
        };
        store.commit(&Batch::default(), Durability::Strict).unwrap();
        let last_commit = rig.trace.borrow().append.unwrap().number - 1;
        return Ok(Observed::Open(if new {
            let empty_debris: Vec<_> = original.keys().copied().filter(|&file| file > 2).collect();
            assert_eq!(debris, empty_debris);
            assert_eq!(
                (epoch, last_commit, run, logs, rows),
                (0, 0, None, vec![], vec![])
            );
            Outcome::New
        } else {
            Outcome::Store(Recovered {
                rows,
                epoch,
                last_commit,
                run,
                logs,
                reserved,
                debris,
            })
        }));
    }
}

fn reader_files(image: &Image) -> crate::Files {
    image
        .iter()
        .map(|(&file, bytes)| (file, bytes.as_ref().clone()))
        .collect()
}

fn compare_inputs(
    original: &Image,
    reader_image: &Image,
    store_image: &Image,
    read: impl FnOnce(&crate::Files) -> Outcome,
) -> Result<(), Difference> {
    let reader_files = reader_files(reader_image);
    if reader_files.len() != original.len()
        || original
            .iter()
            .any(|(number, bytes)| reader_files.get(number) != Some(bytes.as_ref()))
    {
        return Err(Difference::ReaderInput);
    }
    let reader = read(&reader_files);
    let store = observe(original, store_image)?;
    if store.agrees(&reader) {
        Ok(())
    } else {
        Err(Difference::Recovery { reader, store })
    }
}

fn compare(image: &Image) -> Result<(), Difference> {
    if std::env::var_os("EXACT_STORE_COUNT_COMPARISONS").is_some() {
        println!("compared image");
    }
    compare_inputs(image, image, image, read)
}

std::thread_local! {
    /// Opens on a full disk that returned a stopped handle and were compared.
    static STOPPED_OPENS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

struct SubjectStore(exact_store_web::WebStore<Handles>);

impl Subject for SubjectStore {
    fn open(files: Files, epoch: u64) -> Result<Self, OpenError> {
        let rig = Rig::new(files);
        let image = rig.image();
        if let Err(difference) = compare(&image) {
            std::eprintln!(
                "reader comparison for files {:?}: {difference:?}",
                image.keys()
            );
            return Err(OpenError::File(FileRefusal::Host(
                "reader comparison failed".into(),
            )));
        }
        let _ = rig.prepare();
        let result = rig
            .directory()
            .open_checked(dir(), epoch)
            .and_then(|mut store| {
                if !rig.trace.borrow().no_space_during_mutation {
                    return Ok(store);
                }
                // The explorer models writer admission. A stopped open must still
                // return the reader's prefix and leave the writer epoch unpublished.
                let Outcome::Store(expected) = read(&reader_files(&image)) else {
                    panic!("the stopped store has no readable prefix");
                };
                assert_eq!(rows(&store), Ok(expected.rows));
                assert!(rig.trace.borrow().manifests.is_empty());
                assert!(store.needed().is_empty() && store.finished().is_empty());
                let before = rig.disk.crash();
                assert_eq!(store.maintain(), Err(Refusal::Full));
                assert_eq!(
                    store.commit(&Batch::default(), Durability::Strict),
                    Err(Refusal::Full)
                );
                assert_eq!(rig.disk.crash(), before);
                STOPPED_OPENS.with(|count| count.set(count.get() + 1));
                Err(exact_store_web::OpenFailure {
                    refusal: Refusal::Full,
                    during_repair: true,
                })
            });
        result
            .map(|store| {
                rig.remove_finished(&store);
                Self(store)
            })
            .map_err(|failure| {
                let error = match failure.refusal {
                    Refusal::CannotRecover(_) => return OpenError::CannotRecover,
                    Refusal::Full => FileRefusal::NoSpace,
                    Refusal::HostFailure(reason) => FileRefusal::Host(reason),
                    error => FileRefusal::Host(error.to_string()),
                };
                if failure.during_repair {
                    OpenError::Repair(error)
                } else {
                    OpenError::File(error)
                }
            })
    }

    fn commit(&mut self, durability: CrashDurability, edits: &[Edit]) -> Result<(), FileRefusal> {
        let batch = Batch::new(edits.iter().map(|edit| match edit {
            Edit::Put(key, value) => Operation::Put(key.clone(), value.clone()),
            Edit::Delete(key) => Operation::Delete(key.clone()),
        }))
        .unwrap();
        self.0
            .commit(
                &batch,
                match durability {
                    CrashDurability::Relaxed => Durability::Relaxed,
                    CrashDurability::Strict => Durability::Strict,
                },
            )
            .map_err(|error| match error {
                Refusal::Full => FileRefusal::NoSpace,
                Refusal::HostFailure(reason) if reason.starts_with("host ran out of space") => {
                    FileRefusal::NoSpace
                }
                Refusal::HostFailure(reason) => FileRefusal::Host(reason),
                error => FileRefusal::Host(error.to_string()),
            })
    }

    fn entries(&self) -> Rows {
        rows(&self.0).unwrap()
    }
}

fn log_scripts(seeds: u64, limits: Limits) {
    let start = Instant::now();
    let mut images = 0;
    for (seed, script) in crash_schedules::log_scripts(seeds) {
        let report = explore::<SubjectStore>(seed, &script, limits).unwrap();
        assert!(
            report.script.exhaustive.1 + report.script.sampled.1 > 0,
            "{seed}: no script images"
        );
        assert!(
            report.recovery.exhaustive.1 + report.recovery.sampled.1 > 0,
            "{seed}: no recovery images"
        );
        images += report.exhaustive_states + report.sampled_states;
    }
    let stopped = STOPPED_OPENS.get();
    assert!(stopped >= 100, "{stopped} stopped opens compared");
    println!(
        "explorer: {} scripts, {images} generated images, {stopped} stopped opens, {:?} wall",
        seeds + 2,
        start.elapsed()
    );
}

#[test]
fn recovered_images_agree() {
    log_scripts(
        2,
        Limits {
            exhaustive: 16,
            samples: 4,
        },
    );
    scenarios_tests::compare_scenarios();
}

#[test]
#[ignore = "longer crash search"]
fn hourly_recovered_images_agree() {
    log_scripts(
        64,
        Limits {
            exhaustive: 1024,
            samples: 64,
        },
    );
    scenarios_tests::compare_scenarios();
}

use crash_schedules::write;

fn put(key: u8, size: usize) -> Operation {
    Operation::Put(vec![key], vec![key; size])
}

fn probe(crash: &Crash, exhaustive: usize, samples: usize) -> usize {
    let images = crash.states(17, exhaustive, samples).images;
    for (image, choices) in &images {
        compare(image).unwrap_or_else(|difference| panic!("crash {choices}: {difference:?}"));
    }
    images.len()
}

#[test]
fn format_cases_agree_except_where_the_store_accepts_an_invalid_run() {
    use crate::cases_tests::cases;

    // Only a count of every row can check the footer's total.
    let mut exceptions = [(
        "a run that holds a row count that is not its rows",
        Rule::RunFooter,
        vec![(b"a".to_vec(), b"1".to_vec())],
        false,
    )];
    let exception_count = exceptions.len();
    let mut failures = Vec::new();
    let mut block_refusals = 0;
    for case in cases() {
        let image: Image = case
            .files()
            .into_iter()
            .map(|(number, bytes)| (number, bytes.into()))
            .collect();
        let result = compare_inputs(&image, &image, &image, read);
        if matches!(
            case.name.as_str(),
            "a run that holds two entries in a block above 4,096 bytes"
                | "a run that holds a maximum key length that is shorter than a key in the block"
        ) {
            // Both refuse it: the reader by the block rule, the store when it reads the block.
            assert_eq!(case.want, Outcome::CannotRecover(Rule::RunBlock));
            assert_eq!(observe(&image, &image), Ok(Observed::RunReadRefused));
            block_refusals += 1;
            if case.name.contains("above 4,096") {
                // §7: a miss beside an oversized block is answered from the index alone.
                let rig = Rig::new(Files::from_image(image.clone()));
                let _ = rig.prepare();
                let store = rig.directory().open(dir(), 7).unwrap();
                assert_eq!(store.get(b"b"), Ok(None));
                assert!(store.get(b"a").is_err());
            }
        }
        if let Some((_, rule, rows, found)) =
            exceptions.iter_mut().find(|(name, ..)| *name == case.name)
        {
            let want = Outcome::Store(Recovered {
                rows: rows.clone(),
                last_commit: 9,
                run: Some(3),
                logs: vec![5],
                reserved: None,
                epoch: 7,
                debris: vec![],
            });
            *found = matches!(result, Err(Difference::Recovery {
                reader: Outcome::CannotRecover(actual),
                store: Observed::Open(store),
            }) if actual == *rule && store == want);
        } else if let Err(difference) = result {
            failures.push(std::format!("{}: {difference:?}", case.name));
        }
    }
    for (name, _, _, found) in exceptions {
        if !found {
            failures.push(std::format!(
                "listed difference changed or was not reached: {name}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert_eq!(block_refusals, 2);
    println!(
        "format cases: {} agreements, {exception_count} listed differences",
        cases().len() - exception_count
    );
}

/// §5 and §7: the reader gives each 4 MiB bound the text's outcome and the store agrees.
#[test]
fn entries_are_bounded_at_4_mib_with_their_headers() {
    let bounds = crate::cases_tests::bounds();
    for case in &bounds {
        let files = case.files();
        let image: Image = files
            .into_iter()
            .map(|(number, bytes)| (number, bytes.into()))
            .collect();
        let store = observe(&image, &image);
        assert!(
            store.as_ref().is_ok_and(|store| store.agrees(&case.want)),
            "the store: {}",
            case.name
        );
        assert!(
            read(&reader_files(&image)) == case.want,
            "the reader: {}",
            case.name
        );
    }
    assert_eq!(bounds.len(), 5);
    println!("4 MiB bounds: {} cases agree", bounds.len());
}

fn actual_log(write_log: impl FnOnce(&Rig, &mut exact_store_web::WebStore<Handles>)) -> Rig {
    let rig = Rig::new(Files::default());
    let _ = rig.prepare();
    let mut store = rig.directory().open(dir(), 1).unwrap();
    write_log(&rig, &mut store);
    rig
}

fn first_commit_image(key: u8) -> Image {
    actual_log(|_, store| write(store, [put(key, 1)], Durability::Strict)).image()
}

fn seed_finding(seed: Seed, image: &Image) -> Difference {
    let cases = crate::cases_tests::cases();
    for case in cases {
        assert_eq!(
            read_seeded(&case.files(), seed),
            case.want,
            "{seed:?}: {}",
            case.name
        );
    }
    println!("{seed:?} passes the {} format cases", cases.len());
    compare_inputs(image, image, image, read).unwrap();
    compare_inputs(image, image, image, |files| read_seeded(files, seed))
        .expect_err("crash comparison accepted the seeded reader")
}

#[test]
fn seeded_manifest_checksum_omits_the_header() {
    let image = first_commit_image(1);
    let difference = seed_finding(Seed::ManifestChecksumAfterHeader, &image);
    assert!(matches!(difference, Difference::Recovery {
        reader: Outcome::Store(reader),
        store: Observed::Open(Outcome::Store(store)),
    } if reader.reserved == Some(2) && reader.epoch == 0
        && store.logs == [2] && store.epoch == 1 && reader.rows == store.rows));
    println!("manifest span seed selects the reservation instead of the live publication");
}

#[test]
fn seeded_first_commit_is_numbered_zero() {
    let image = first_commit_image(1);
    let difference = seed_finding(Seed::FirstCommitZero, &image);
    assert!(matches!(difference, Difference::Recovery {
        reader: Outcome::CannotRecover(Rule::Sequence),
        store: Observed::Open(Outcome::Store(store)),
    } if store.rows == [(vec![1], vec![1])] && store.last_commit == 1));
    println!("commit number seed loses the first acknowledged row");
}

#[test]
fn seeded_boundary_search_starts_one_unit_late() {
    let mut packed = None;
    let rig = actual_log(|rig, store| {
        write(
            store,
            [put(1, 4 * exact_store_faults::UNIT)],
            Durability::Relaxed,
        );
        write(store, [put(2, 1)], Durability::Strict);
        packed = rig.trace.borrow().append;
        write(store, [put(3, 1)], Durability::Strict);
    });
    let packed = packed.unwrap();
    let witness = rig.trace.borrow().append.unwrap();
    assert_eq!((packed.number, witness.number), (2, 3));
    assert_eq!(
        packed.at.next_multiple_of(exact_store_faults::UNIT as u64),
        witness.at
    );
    let image = rig
        .disk
        .crash()
        .flipped(packed.file, packed.at + 39, 0)
        .unwrap()
        .resolve("-")
        .unwrap();
    let difference = seed_finding(Seed::BoundaryAfterLongReplay, &image);
    assert!(matches!(difference, Difference::Recovery {
        reader: Outcome::Store(reader),
        store: Observed::Open(Outcome::CannotRecover(Rule::LostFlushed)),
    } if reader.last_commit == 1 && reader.rows.len() == 1));
    println!("boundary seed misses commit 3's evidence that the flush covered commit 2");
}

#[test]
fn seeded_image_producer_supplies_another_crash_to_both_sides() {
    let original = first_commit_image(1);
    let switched = first_commit_image(2);
    for image in [&original, &switched] {
        compare_inputs(image, image, image, read).unwrap();
    }
    assert_eq!(
        compare_inputs(&original, &switched, &switched, read),
        Err(Difference::ReaderInput)
    );
    assert_eq!(
        compare_inputs(&original, &original, &switched, read),
        Err(Difference::StoreInput)
    );
    println!("substituting an agreeing pair of inputs fails crash image identity");
}

/// A file the host has removed is absent from the image. Each file of a live store is
/// removed in turn: the reader and the store must agree on what is left.
#[test]
fn an_image_without_each_file_agrees() {
    let image = first_commit_image(1);
    let mut outcomes = Vec::new();
    for &file in image.keys() {
        let mut removed = image.clone();
        removed.remove(&file);
        compare(&removed).unwrap_or_else(|difference| panic!("without {file}: {difference:?}"));
        outcomes.push(match read(&reader_files(&removed)) {
            Outcome::Store(store) => std::format!("{file}: store, {} rows", store.rows.len()),
            outcome => std::format!("{file}: {outcome:?}"),
        });
    }
    println!("removed files: {outcomes:?}");
    assert_eq!(outcomes.len(), 3, "two slots and one log");
    assert_eq!(
        outcomes[2],
        std::format!("2: {:?}", Outcome::CannotRecover(Rule::Missing))
    );
}
