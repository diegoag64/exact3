use super::*;
use exact_store_api::Operation;
use exact_store_faults::Durability as CrashDurability;
use exact_store_faults::{
    explore, generated, replay, Call, Edit, Limits, OpenError, Report, Rows, Rule, Step, Subject,
};
use std::time::Instant;
use CrashDurability::{Relaxed, Strict};

const LIMITS: Limits = Limits {
    exhaustive: 96,
    samples: 16,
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
    let scripts = (0..seeds)
        .map(|seed| {
            let mut script = generated(seed, 8);
            script.insert(4, Step::Takeover(42));
            script.insert(5, Step::Stale(Strict, put(20)));
            (seed, script)
        })
        .chain([
            (
                17,
                vec![
                    Step::Commit(Strict, put(1)),
                    Step::Commit(
                        Relaxed,
                        vec![Edit::Put(vec![2], vec![2; 8192]), Edit::Delete(vec![1])],
                    ),
                    Step::Commit(Strict, vec![]),
                    Step::Commit(Strict, put(3)),
                    corrupt(true),
                ],
            ),
            (17, vec![Step::Commit(Strict, put(1)), corrupt(false)]),
        ]);
    let mut total = Report::default();
    for (seed, script) in scripts {
        let counts = explore::<SubjectStore<0>>(seed, &script, limits)
            .unwrap_or_else(|finding| panic!("{finding} {:?}", finding.report));
        total.exhaustive_states += counts.exhaustive_states;
        total.sampled_states += counts.sampled_states;
        total.exhaustive_points += counts.exhaustive_points;
        total.sampled_points += counts.sampled_points;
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
    let control = WebDirectory::new(TestHost::default());
    control.open(dir, 7).unwrap();
    let last = control.host.counts.get().total();
    let mut images = 0;
    for call in 1..=last {
        let disk = Files::default();
        disk.fail_at(call as usize, FileRefusal::NoSpace);
        let first = WebDirectory::new(TestHost::with_disk(disk.clone()));
        assert!(
            matches!(first.open(dir, 7), Err(Refusal::Full)),
            "call {call}"
        );
        for (image, choices) in disk.crash().states(17, 96, 16).images {
            images += 1;
            let debris = Files::from_image(image.clone());
            let empty = WebDirectory::new(TestHost::with_disk(debris.clone()));
            empty.destroy(dir).unwrap_or_else(|error| {
                panic!("destroy after call {call}, crash {choices}: {error}")
            });
            assert!(debris.present().is_empty());
            assert_eq!(empty.open(dir, 0).unwrap().get(&[1]), Ok(None));
            let reopened = WebDirectory::new(TestHost::with_disk(Files::from_image(image)));
            let mut handle = reopened
                .open(dir, 7)
                .unwrap_or_else(|error| panic!("call {call}, crash {choices}: {error}"));
            assert_eq!(handle.get(&[1]), Ok(None));
            let batch = Batch::new([Operation::Put(vec![1], vec![7])]).unwrap();
            handle.commit(&batch, Durability::Strict).unwrap();
            let disk = reopened.host.dirs.borrow()[dir].0.clone();
            let image = disk.crash().resolve("-").unwrap();
            assert_eq!(image[&2].len(), UNIT + 40);
            let fresh = WebDirectory::new(TestHost::with_disk(Files::from_image(image)));
            assert!(matches!(
                fresh.open(dir, 6),
                Err(Refusal::Superseded { recorded: 7, .. })
            ));
            assert_eq!(fresh.open(dir, 7).unwrap().get(&[1]), Ok(Some(vec![7])));
        }
    }
    assert!(images >= 24, "{images}");
    println!("initialization: {images} images at {last} refused calls");
}

#[test]
fn repair_refusal_preserves_the_prefix_and_epoch() {
    use exact_store_faults::UNIT;

    let dir = Path::new("");
    let source = WebDirectory::new(TestHost::default());
    let mut handle = source.open(dir, 1).unwrap();
    let first = Batch::new([Operation::Put(vec![1], vec![7])]).unwrap();
    handle.commit(&first, Durability::Strict).unwrap();
    let mut disk = source.host.dirs.borrow()[dir].0.clone();
    disk.write(2, (UNIT + 40) as u64, &[0xff]).unwrap();
    disk.flush(2).unwrap();
    let image = disk.crash().resolve("-").unwrap();

    let control = WebDirectory::new(TestHost::with_disk(Files::from_image(image.clone())));
    assert_eq!(control.open(dir, 2).unwrap().get(&[1]), Ok(Some(vec![7])));
    let all = control.host.counts.get().total();
    let disk = Files::from_image(image.clone());
    let real = WebDirectory::new(TestHost::with_disk(disk.clone()));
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
        let reopened = WebDirectory::new(TestHost::with_disk(Files::from_image(crashed)));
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
        let before = disk.crash();
        let directory = WebDirectory::new(TestHost::with_disk(disk.clone()));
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
    let directory = WebDirectory::new(TestHost::with_disk(disk.clone()));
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
    let directory = WebDirectory::new(TestHost::with_disk(disk.clone()));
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
    let before = disk.crash();
    let directory = WebDirectory::new(TestHost::with_disk(disk.clone()));
    assert!(matches!(
        directory.open(dir, 1),
        Err(Refusal::CannotRecover(_))
    ));
    assert_eq!(disk.crash(), before);
}
