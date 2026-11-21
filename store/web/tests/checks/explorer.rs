use super::*;
use exact_store_api::Operation;
use exact_store_faults::Durability as CrashDurability;
use exact_store_faults::{
    explore, replay, Call, Edit, Limits, OpenError, Report, Rows, Rule, Step, Subject,
};
use std::time::Instant;
use CrashDurability::{Relaxed, Strict};

const LIMITS: Limits = Limits {
    exhaustive: 16,
    samples: 4,
};

struct SubjectStore<const DEFECT: u8>(WebStore<CountedFiles>);

impl<const DEFECT: u8> Subject for SubjectStore<DEFECT> {
    fn open(files: Files, epoch: u64) -> Result<Self, OpenError> {
        let defect = match DEFECT {
            0 => Defect::None,
            1 => Defect::EarlyAck,
            2 => Defect::Checksum,
            3 => Defect::ApplyBeforeWrite,
            4 => Defect::Retry,
            5 => Defect::DropLastEdit,
            _ => unreachable!(),
        };
        let store =
            directory(TestHost::with_disk(files), defect).open_checked(Path::new(""), epoch);
        // The explorer models writer admission. A readable stopped handle
        // still refused to open a writer.
        let store = store.and_then(|store| match store.stopped {
            Some(refusal) => Err(OpenFailure {
                refusal,
                during_repair: true,
            }),
            None => Ok(store),
        });
        store.map(Self).map_err(|failure| {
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
        .map_err(|error| FileRefusal::Host(error.to_string()))?;
        self.0
            .commit(
                &batch,
                match durability {
                    Strict => Durability::Strict,
                    Relaxed => Durability::Relaxed,
                },
            )
            .map_err(|error| match error {
                Refusal::Full => FileRefusal::NoSpace,
                Refusal::HostFailure(reason) if reason == UNCERTAIN_SPACE => FileRefusal::NoSpace,
                Refusal::HostFailure(reason) => FileRefusal::Host(reason),
                error => FileRefusal::Host(error.to_string()),
            })
    }

    fn entries(&self) -> Rows {
        let mut rows = Vec::new();
        self.0
            .range(ALL, &mut |key, value| {
                rows.push((key.to_vec(), value.to_vec()));
                true
            })
            .unwrap();
        rows
    }
}

fn put(key: u8) -> Vec<Edit> {
    vec![Edit::Put(vec![key], vec![key])]
}

fn corrupt(must_refuse: bool) -> Step {
    Step::Corrupt {
        commit: 1,
        file: 2,
        offset: 4131,
        bit: 0,
        must_refuse,
    }
}

fn reject<const DEFECT: u8>(rule: Rule, script: &[Step]) {
    explore::<SubjectStore<0>>(17, script, LIMITS).unwrap();
    let finding = explore::<SubjectStore<DEFECT>>(17, script, LIMITS)
        .expect_err("explorer accepted a seeded store");
    println!("{finding}");
    assert_eq!(finding.rule, rule);
    assert_eq!(
        replay::<SubjectStore<DEFECT>>(script, &finding.line)
            .unwrap()
            .line,
        finding.line
    );
}

#[test]
fn seeded_early_ack() {
    reject::<1>(Rule::Strict, &[Step::Commit(Strict, put(1))]);
}

#[test]
fn seeded_checksum() {
    reject::<2>(
        Rule::WholePrefix,
        &[Step::Commit(Strict, put(1)), corrupt(false)],
    );
}

#[test]
fn seeded_apply_before_write() {
    reject::<3>(Rule::Refusal, &[Step::Refuse(Call::Write, Strict, put(1))]);
}

#[test]
#[ignore = "hourly: a retry seeded after a refused write and a refused flush"]
fn seeded_retry_after_refusal() {
    for call in [Call::Write, Call::Flush] {
        reject::<4>(
            Rule::Refusal,
            &[
                Step::Refuse(call, Strict, put(1)),
                Step::Commit(Strict, put(2)),
            ],
        );
    }
}

#[test]
fn seeded_recovery_edit() {
    reject::<5>(
        Rule::WholePrefix,
        &[Step::Commit(
            Strict,
            vec![Edit::Put(vec![1], vec![1]), Edit::Put(vec![2], vec![2])],
        )],
    );
}

fn measure(seeds: u64, limits: Limits) {
    let start = Instant::now();
    let mut total = Report::default();
    for (seed, script) in crash_schedules::log_scripts(seeds) {
        let counts = explore::<SubjectStore<0>>(seed, &script, limits)
            .unwrap_or_else(|finding| panic!("{finding} {:?}", finding.report));
        total.exhaustive_states += counts.exhaustive_states;
        total.sampled_states += counts.sampled_states;
        total.exhaustive_points += counts.exhaustive_points;
        total.sampled_points += counts.sampled_points;
        for (target, found) in [
            (&mut total.script.exhaustive, counts.script.exhaustive),
            (&mut total.script.sampled, counts.script.sampled),
            (&mut total.recovery.exhaustive, counts.recovery.exhaustive),
            (&mut total.recovery.sampled, counts.recovery.sampled),
        ] {
            target.0 += found.0;
            target.1 += found.1;
        }
    }
    println!(
        "web explorer over {seeds} seeds and two scripts: {total:?}, {:?} wall",
        start.elapsed()
    );
    assert!(
        total.exhaustive_states >= 12 && total.sampled_states >= 8,
        "{total:?}"
    );
}

#[test]
fn web_survives_crashes() {
    measure(1, LIMITS);
}

#[test]
#[ignore = "hourly: two generated scripts at the small limits"]
fn hourly_web_survives_crashes_of_two_scripts_at_the_small_limits() {
    measure(2, LIMITS);
}

#[test]
#[ignore = "longer crash search"]
fn hourly_web_survives_crashes() {
    measure(
        64,
        Limits {
            exhaustive: 1024,
            samples: 64,
        },
    );
}

#[test]
fn interrupted_initialization_reopens() {
    use exact_store_faults::UNIT;

    let dir = Path::new("");
    let control = Driver::new(TestHost::default());
    control.open(dir, 7).unwrap();
    let last = control.host.counts.get().total();
    let images = crash_schedules::initialization_refusals(
        last as usize,
        |disk| {
            Driver::new(TestHost::with_disk(disk.clone()))
                .open(dir, 7)
                .map(drop)
        },
        |image, call, choices| {
            let debris = Files::from_image(image.clone());
            let empty = Driver::new(TestHost::with_disk(debris.clone()));
            empty.destroy(dir).unwrap_or_else(|error| {
                panic!("destroy after call {call}, crash {choices}: {error}")
            });
            assert!(debris.present().iter().all(|&number| number <= 2));
            assert_eq!(empty.open(dir, 0).unwrap().get(&[1]), Ok(None));
            let reopened = Driver::new(TestHost::with_disk(Files::from_image(image)));
            let mut handle = reopened
                .open(dir, 7)
                .unwrap_or_else(|error| panic!("call {call}, crash {choices}: {error}"));
            assert_eq!(handle.get(&[1]), Ok(None));
            let batch = Batch::new([Operation::Put(vec![1], vec![7])]).unwrap();
            handle.commit(&batch, Durability::Strict).unwrap();
            let disk = reopened.host.dirs.borrow()[dir].0.clone();
            let image = disk.crash().resolve("-").unwrap();
            assert_eq!(image[&2].len(), UNIT + 40);
            let fresh = Driver::new(TestHost::with_disk(Files::from_image(image)));
            assert!(matches!(
                fresh.open(dir, 6),
                Err(Refusal::Superseded { recorded: 7, .. })
            ));
            assert_eq!(fresh.open(dir, 7).unwrap().get(&[1]), Ok(Some(vec![7])));
        },
    );
    assert!(images >= 24, "{images}");
    println!("initialization: {images} images at {last} refused calls");
}

#[test]
fn repair_refusal_preserves_the_prefix_and_epoch() {
    use exact_store_faults::UNIT;

    let dir = Path::new("");
    let source = Driver::new(TestHost::default());
    let mut handle = source.open(dir, 1).unwrap();
    let first = Batch::new([Operation::Put(vec![1], vec![7])]).unwrap();
    handle.commit(&first, Durability::Strict).unwrap();
    let mut disk = source.host.dirs.borrow()[dir].0.clone();
    disk.write(2, (UNIT + 40) as u64, &[0xff]).unwrap();
    disk.flush(2).unwrap();
    let image = disk.crash().resolve("-").unwrap();

    let control = Driver::new(TestHost::with_disk(Files::from_image(image.clone())));
    assert_eq!(control.open(dir, 2).unwrap().get(&[1]), Ok(Some(vec![7])));
    let all = control.host.counts.get().total();
    let disk = Files::from_image(image.clone());
    let real = Driver::new(TestHost::with_disk(disk.clone()));
    disk.fail_at(
        all as usize - 2,
        FileRefusal::Host("repair flush refused".into()),
    );
    assert!(matches!(real.open_checked(dir, 2),
        Err(OpenFailure { refusal: Refusal::HostFailure(reason), during_repair: true })
            if reason == "repair flush refused"));

    for (crashed, _) in disk.crash().states(17, 96, 16).images {
        assert_eq!(crashed[&0], image[&0]);
        assert_eq!(crashed[&1], image[&1]);
        let reopened = Driver::new(TestHost::with_disk(Files::from_image(crashed)));
        assert_eq!(reopened.open(dir, 1).unwrap().get(&[1]), Ok(Some(vec![7])));
    }
}

#[test]
fn file_identity_and_format_are_refused_without_editing() {
    use super::super::format::{checksum, header};

    let dir = Path::new("");
    let open = |data: &[u8], expected: Refusal| {
        let mut disk = Files::default();
        disk.create(0).unwrap();
        disk.write(0, 0, data).unwrap();
        disk.flush(0).unwrap();
        let directory = Driver::new(TestHost::with_disk(disk.clone()));
        directory.prepare(dir);
        let before = disk.crash();
        assert_eq!(directory.open(dir, 1).err(), Some(expected.clone()));
        assert_eq!(directory.destroy(dir), Err(expected));
        assert_eq!(disk.crash(), before);
    };
    for foreign in [b"file".as_slice(), b"X", b"another file"] {
        open(foreign, Refusal::NotAByteStore);
    }
    let mut newer = header(1);
    newer[8] = 2;
    let crc = checksum(&[&newer[..12]]);
    newer[12..16].copy_from_slice(&crc.to_le_bytes());
    open(&newer, Refusal::UnsupportedFormat { version: 2 });

    let mut disk = Files::default();
    let directory = Driver::new(TestHost::with_disk(disk.clone()));
    let mut writer = directory.open(dir, 1).unwrap();
    disk.write(0, 0, &newer).unwrap();
    disk.flush(0).unwrap();
    let before = disk.crash();
    let future = Refusal::UnsupportedFormat { version: 2 };
    assert_eq!(
        writer.commit(&Batch::default(), Durability::Strict),
        Err(future.clone())
    );
    directory.close(writer).unwrap();
    assert_eq!(directory.open(dir, 1).err(), Some(future.clone()));
    assert_eq!(directory.destroy(dir), Err(future));
    assert_eq!(disk.crash(), before);

    let mut disk = Files::default();
    disk.create(2).unwrap();
    disk.flush(2).unwrap();
    disk.create(3).unwrap();
    disk.flush(3).unwrap();
    let directory = Driver::new(TestHost::with_disk(disk.clone()));
    directory.close(directory.open(dir, 1).unwrap()).unwrap();
    assert_eq!(disk.present(), [0, 1, 2]);

    disk.truncate(2, 0).unwrap();
    disk.flush(2).unwrap();
    let before = disk.crash();
    assert!(matches!(
        directory.open(dir, 1),
        Err(Refusal::CannotRecover(_))
    ));
    assert_eq!(disk.crash(), before);
    directory.destroy(dir).unwrap();

    let mut disk = Files::default();
    disk.create(2).unwrap();
    disk.write(2, 0, b"foreign numbered file").unwrap();
    disk.flush(2).unwrap();
    let directory = Driver::new(TestHost::with_disk(disk.clone()));
    directory.prepare(dir);
    let before = disk.crash();
    assert!(matches!(
        directory.open(dir, 1),
        Err(Refusal::CannotRecover(_))
    ));
    assert_eq!(disk.crash(), before);
}

fn flush_after_open(defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let driver = directory(TestHost::default(), defect);
    let mut store = driver.open(dir, 1).unwrap();
    let batch = |key| Batch::new([Operation::Put(vec![key], vec![key])]).unwrap();
    store.commit(&batch(1), Durability::Strict).unwrap();
    driver.close(store).unwrap();
    driver.close(driver.open(dir, 1).unwrap()).unwrap();

    let counts = driver.host.counts.get();
    let mut store = driver.open(dir, 1).unwrap();
    let after = driver.host.counts.get();
    assert_eq!(after.flushes - counts.flushes, 1);
    assert_eq!(after.trims - counts.trims, 0);
    assert_eq!(after.writes - counts.writes, 0);
    store.commit(&batch(2), Durability::Relaxed).unwrap();
    store.commit(&batch(3), Durability::Strict).unwrap();
    let image = driver.prepare(dir).crash().resolve("-").unwrap();
    let recovered = Driver::new(TestHost::with_disk(Files::from_image(image)));
    let recovered = match recovered.open(dir, 1) {
        Err(Refusal::CannotRecover(reason))
            if reason == "complete log record does not follow its predecessor" =>
        {
            return Err("the oldest unflushed number made the aligned successor invalid");
        }
        result => result.unwrap(),
    };
    if recovered.get_many(&[&[1], &[2], &[3]])
        != Ok(vec![Some(vec![1]), Some(vec![2]), Some(vec![3])])
    {
        return Err("clean reopen lost later acknowledged records");
    }
    Ok(())
}

#[test]
fn a_clean_open_flushes_and_the_next_record_certifies_the_prefix() {
    flush_after_open(Defect::None).unwrap();
}

#[test]
fn only_a_whole_boundary_record_closes_the_corruption_window() {
    let dir = Path::new("");
    let driver = Driver::new(TestHost::default());
    let mut store = driver.open(dir, 1).unwrap();
    for (key, mode) in [
        (1, Durability::Strict),
        (2, Durability::Relaxed),
        (3, Durability::Relaxed),
    ] {
        let batch = Batch::new([Operation::Put(vec![key], vec![key])]).unwrap();
        store.commit(&batch, mode).unwrap();
    }
    let mut disk = driver.prepare(dir);
    disk.flush(2).unwrap();
    let (first, second) = (4096 + 35, 8192 + 35);
    let damaged = disk.crash().flipped(2, first, 0).unwrap();
    let terminal = Driver::new(TestHost::with_disk(Files::from_image(
        damaged.resolve("-").unwrap(),
    )));
    assert!(matches!(
        terminal.open(dir, 1),
        Err(Refusal::CannotRecover(_))
    ));

    let damaged = damaged.flipped(2, second, 0).unwrap();
    let earlier = Driver::new(TestHost::with_disk(Files::from_image(
        damaged.resolve("-").unwrap(),
    )));
    let recovered = earlier.open(dir, 1).unwrap();
    assert_eq!(recovered.get_many(&[&[1], &[2], &[3]]), Ok(vec![None; 3]));
}

#[test]
fn seeded_stale_flushed_through_after_open() {
    assert_eq!(
        flush_after_open(Defect::StaleOpenThrough),
        Err("the oldest unflushed number made the aligned successor invalid")
    );
}

/// Why an open flushes a log that holds no record and that it did not cut (LLP
/// 1172.026.004.000 §5). A crash keeps the second unit of a relaxed commit and loses the
/// first. An open cuts that tail and is ended before its flush, so the cut is pending.
/// The next open finds one unit and no record; a relaxed commit of the same key follows,
/// whose first unit equals the lost one, and then a crash. Every image must hold that
/// commit or no row. Where the open did not flush, the cut can be lost with the new
/// record's second unit, and the image is the discarded commit whole.
fn pending_cut(defect: Defect) -> Result<usize, &'static str> {
    let dir = Path::new("");
    let put = |last: u8| {
        let mut value = vec![7; 6000];
        value[5999] = last;
        Batch::new([Operation::Put(vec![1], value)]).unwrap()
    };
    let scratch = Driver::new(TestHost::default());
    let mut store = scratch.open(dir, 1).unwrap();
    store.commit(&put(1), Durability::Relaxed).unwrap();
    let mut files = scratch.prepare(dir);
    let mut record = vec![0; files.len(2).unwrap() as usize];
    files.read(2, 0, &mut record).unwrap();
    assert!(record.len() > 8192);

    let driver = directory(TestHost::default(), defect);
    driver.close(driver.open(dir, 1).unwrap()).unwrap();
    let mut disk = driver.prepare(dir);
    disk.write(2, 8192, &record[8192..]).unwrap();
    disk.flush(2).unwrap();
    disk.truncate(2, 4096).unwrap();
    let counts = driver.host.counts.get();
    let mut store = driver.open(dir, 1).unwrap();
    let after = driver.host.counts.get();
    assert_eq!(
        (after.trims - counts.trims, after.writes - counts.writes),
        (0, 0)
    );
    assert_eq!(store.get(&[1]), Ok(None));
    store.commit(&put(2), Durability::Relaxed).unwrap();
    let states = driver.prepare(dir).crash().states(0, 1 << 16, 0);
    assert!(states.exhaustive);
    let images = states.images.len();
    for (image, _) in states.images {
        let recovered = Driver::new(TestHost::with_disk(Files::from_image(image)));
        match recovered.open(dir, 1).unwrap().get(&[1]).unwrap() {
            Some(value) if value[5999] == 1 => return Err("a commit an open discarded came back"),
            Some(value) => assert_eq!(value[5999], 2),
            None => {}
        }
    }
    Ok(images)
}

#[test]
fn an_open_flushes_a_log_with_no_record_for_a_cut_left_pending() {
    let images = pending_cut(Defect::None).unwrap();
    println!("an open over a pending cut and a relaxed commit: {images} crash images, none with the discarded commit");
}

#[test]
fn seeded_open_that_leaves_an_empty_log_unflushed_brings_back_a_discarded_commit() {
    assert_eq!(
        pending_cut(Defect::UncertifiedEmptyLog),
        Err("a commit an open discarded came back")
    );
}

#[test]
fn refuses_short_manifest_slots_without_writing() {
    let dir = Path::new("");
    let driver = Driver::new(TestHost::default());
    let mut store = driver.open(dir, 1).unwrap();
    let batch = Batch::new([Operation::Put(vec![1], vec![7])]).unwrap();
    store.commit(&batch, Durability::Strict).unwrap();
    driver.close(store).unwrap();
    let mut disk = driver.prepare(dir);
    disk.truncate(0, 68).unwrap();
    disk.flush(0).unwrap();
    disk.truncate(1, 72).unwrap();
    disk.flush(1).unwrap();

    let before = disk.crash().resolve("-").unwrap();
    assert!(matches!(
        driver.open(dir, 2),
        Err(Refusal::CannotRecover(_))
    ));
    assert_eq!(disk.crash().resolve("-").unwrap(), before);
}

fn first_writer_cut(defect: Defect) -> Result<(), Refusal> {
    let dir = Path::new("");
    let disk = Files::default();
    let driver = directory(TestHost::with_disk(disk.clone()), defect);
    // The reservation flush returned. Refuse the first log write.
    disk.fail_at(7, FileRefusal::NoSpace);
    assert!(matches!(driver.open(dir, 9), Err(Refusal::Full)));

    let mut images = 0;
    for (image, _) in disk.crash().states(17, 96, 16).images {
        images += 1;
        let reopened = Driver::new(TestHost::with_disk(Files::from_image(image)));
        let mut writer = reopened.open(dir, 1)?;
        writer
            .commit(&Batch::default(), Durability::Strict)
            .unwrap();
        reopened.close(writer).unwrap();
        assert!(matches!(
            reopened.open(dir, 0),
            Err(Refusal::Superseded { recorded: 1, .. })
        ));
    }
    assert!(images >= 3);
    println!("preflush first writer: {images} images");
    Ok(())
}

#[test]
fn a_crash_before_the_first_log_flush_publishes_no_epoch() {
    assert_eq!(first_writer_cut(Defect::None), Ok(()));
}

#[test]
fn seeded_first_epoch_published_before_its_log_flush() {
    assert_eq!(
        first_writer_cut(Defect::PrematureEpoch),
        Err(Refusal::Superseded {
            requested: 1,
            recorded: 9
        })
    );
}

fn full_repair(full_extension: bool, defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let source = Driver::new(TestHost::default());
    let mut handle = source.open(dir, 1).unwrap();
    let batch = Batch::new([Operation::Put(vec![1], vec![7])]).unwrap();
    handle.commit(&batch, Durability::Strict).unwrap();
    let mut disk = source.prepare(dir);
    if !full_extension {
        disk.truncate(2, 2 * format::UNIT).unwrap();
        disk.flush(2).unwrap();
    }
    let image = disk.crash().resolve("-").unwrap();
    let control = Driver::new(TestHost::with_disk(Files::from_image(image.clone())));
    control.open(dir, 2).unwrap();
    let calls = control.host.counts.get().total();

    let disk = Files::from_image(image.clone());
    let driver = directory(TestHost::with_disk(disk.clone()), defect);
    let before = disk.crash();
    disk.fail_at(
        calls as usize - if full_extension { 3 } else { 2 },
        FileRefusal::NoSpace,
    );
    let mut handle = match driver.open(dir, 2) {
        Ok(handle) => handle,
        Err(Refusal::Full) => return Err("space refusal during safe repair hid a readable store"),
        Err(error) => panic!("unexpected open refusal: {error}"),
    };
    assert_eq!(driver.host.counts.get().writes, 0);
    assert_eq!(handle.get(&[1]), Ok(Some(vec![7])));
    assert_eq!(
        handle.get_many(&[&[1], &[2]]),
        Ok(vec![Some(vec![7]), None])
    );
    let mut rows = Vec::new();
    handle
        .range(ALL, &mut |key, value| {
            rows.push((key.to_vec(), value.to_vec()));
            true
        })
        .unwrap();
    assert_eq!(rows, [(vec![1], vec![7])]);
    let calls = driver.host.counts.get();
    assert_eq!(
        handle.commit(&Batch::default(), Durability::Strict),
        Err(Refusal::Full)
    );
    assert_eq!(handle.maintain(), Err(Refusal::Full));
    assert_eq!(driver.host.counts.get(), calls);
    assert_eq!(disk.crash(), before);
    driver.close(handle).unwrap();
    assert_eq!(driver.open(dir, 1).unwrap().get(&[1]), Ok(Some(vec![7])));
    Ok(())
}

#[test]
fn safe_repair_on_a_full_disk_still_opens_for_reads() {
    for full_extension in [false, true] {
        assert_eq!(
            full_repair(full_extension, Defect::None),
            Ok(()),
            "zero extension refused: {full_extension}"
        );
    }
}

#[test]
fn seeded_safe_repair_hides_a_readable_store() {
    for full_extension in [false, true] {
        let reason = "space refusal during safe repair hid a readable store";
        assert_eq!(
            full_repair(full_extension, Defect::HideFullRepair),
            Err(reason)
        );
        println!("{reason}, zero extension refused: {full_extension}");
    }
}
