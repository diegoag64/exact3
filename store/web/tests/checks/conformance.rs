use super::*;
use exact_store_api::Operation;
use exact_store_conformance::{drive, named_answers, same_epoch_answers};

fn seeds(seeds: u64) {
    let start = std::time::Instant::now();
    for seed in 0..seeds {
        drive(
            &WebDirectory::new(TestHost::default()),
            Path::new("web"),
            seed,
            400,
        )
        .unwrap_or_else(|difference| panic!("{difference}"));
    }
    println!(
        "web: {seeds} seeds, {} generated and {} scripted steps, {:?} wall",
        seeds * 400,
        seeds * 4,
        start.elapsed()
    );
}

#[test]
fn web_against_reference() {
    seeds(8);
}

#[test]
fn web_named_answers() {
    named_answers(
        &WebDirectory::new(TestHost::default()),
        Path::new("answers"),
    );
}

#[test]
fn seeded_duplicate_writer() {
    let dir = Path::new("answers");
    let seeded = directory(TestHost::default(), Defect::DuplicateWriter);
    let failure = same_epoch_answers(&seeded, dir).unwrap_err();
    println!("{failure}");
    assert_eq!(failure.operation, "same-epoch read through second handle");
}

#[test]
fn failed_open_releases_its_writer_claim() {
    let dir = Path::new("");
    let disk = Files::default();
    let directory = WebDirectory::new(TestHost::with_disk(disk.clone()));
    // Refuse the first manifest write, after acquiring the epoch.
    disk.fail_at(4, FileRefusal::NoSpace);
    assert!(matches!(directory.open(dir, 1), Err(Refusal::Full)));
    assert_eq!(directory.host.counts.get().writes, 1);
    let writer = directory.open(dir, 1).unwrap();
    let before = disk.crash();
    assert!(matches!(directory.open(dir, 1), Err(Refusal::Busy)));
    assert_eq!(disk.crash(), before);
    drop(writer);
    assert!(directory.open(dir, 1).is_ok());
}

fn repeat_failed_write(defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let disk = Files::default();
    let directory = directory(TestHost::with_disk(disk.clone()), defect);
    let mut writer = directory.open(dir, 1).unwrap();
    let before = directory.host.counts.get();
    // Two lengths and two reads fence the following log write.
    disk.fail_at(before.total() as usize + 5, FileRefusal::NoSpace);
    let batch = Batch::new([Operation::Put(vec![1], vec![7])]).unwrap();
    assert_eq!(
        writer.commit(&batch, Durability::Strict),
        Err(Refusal::Full)
    );
    let stopped = directory.host.counts.get();
    assert_eq!(stopped.writes, before.writes + 1);
    assert_eq!(stopped.flushes, before.flushes);
    if writer.commit(&batch, Durability::Strict) != Err(Refusal::Full) {
        return Err("stopped writer changed its refusal");
    }
    assert_eq!(directory.host.counts.get(), stopped);
    assert_eq!(writer.get(&[1]), Ok(None));
    directory.close(writer).unwrap();
    let mut writer = directory.open(dir, 1).unwrap();
    assert_eq!(writer.commit(&batch, Durability::Strict), Ok(()));
    assert_eq!(writer.get(&[1]), Ok(Some(vec![7])));
    Ok(())
}

#[test]
fn full_writer_repeats_its_refusal() {
    repeat_failed_write(Defect::None).unwrap();
}

#[test]
fn seeded_forgotten_refusal() {
    let failure = repeat_failed_write(Defect::ForgetRefusal).unwrap_err();
    println!("{failure}");
    assert_eq!(failure, "stopped writer changed its refusal");
    let seeded = directory(TestHost::default(), Defect::ForgetRefusal);
    let failure = drive(&seeded, Path::new("web"), 0, 400).unwrap_err();
    println!("{failure}");
    assert_eq!(failure.operation, "repeated superseded commit");
}

#[test]
#[ignore = "longer byte-store comparison"]
fn hourly_web_against_reference() {
    seeds(200);
}

#[test]
fn seeded_range_order() {
    let test = |defect| {
        drive(
            &directory(TestHost::default(), defect),
            Path::new("web"),
            0,
            400,
        )
    };
    test(Defect::None).unwrap();
    let failure = test(Defect::ForwardOnly).expect_err("accepted a forward-only range");
    println!("{failure}");
    assert_eq!(failure.operation, "range with reads");
}

#[test]
fn seeded_lower_epoch() {
    let test = |defect| {
        drive(
            &directory(TestHost::default(), defect),
            Path::new("web"),
            0,
            400,
        )
    };
    test(Defect::None).unwrap();
    let failure = test(Defect::LowerEpoch).expect_err("accepted a lower epoch");
    println!("{failure}");
    assert_eq!(failure.operation, "lower epoch open");
}

fn aborted_publication(defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let disk = Files::default();
    let directory = directory(TestHost::with_disk(disk.clone()), defect);
    let mut writer = directory.open(dir, 1).unwrap();
    writer
        .commit(
            &Batch::new([Operation::Put(vec![1], vec![7])]).unwrap(),
            Durability::Strict,
        )
        .unwrap();
    directory.close(writer).unwrap();
    directory.close(directory.open(dir, 2).unwrap()).unwrap();

    let start = directory.host.counts.get();
    directory.close(directory.open(dir, 2).unwrap()).unwrap();
    let end = directory.host.counts.get();
    // Start from a fresh image so host call indices are local to this open.
    let image = disk.crash().resolve("-").unwrap();
    let disk = Files::from_image(image);
    let directory = super::directory(TestHost::with_disk(disk.clone()), defect);
    let calls = end.total() - start.total();
    // The higher epoch adds its publication write and flush after recovery.
    disk.fail_at(calls as usize + 2, FileRefusal::NoSpace);
    assert!(matches!(directory.open(dir, 3), Err(Refusal::Full)));
    for (image, _) in disk.crash().states(0, 96, 16).images {
        let fresh = WebDirectory::new(TestHost::with_disk(Files::from_image(image)));
        if !matches!(
            fresh.open(dir, 1),
            Err(Refusal::Superseded {
                recorded: 2 | 3,
                ..
            })
        ) {
            return Err("interrupted publication lost the latest recorded epoch");
        }
        assert_eq!(fresh.open(dir, 3).unwrap().get(&[1]), Ok(Some(vec![7])));
    }
    Ok(())
}

#[test]
fn seeded_overwrite_manifest() {
    aborted_publication(Defect::None).unwrap();
    let failure = aborted_publication(Defect::OverwriteManifest).unwrap_err();
    println!("{failure}");
    assert_eq!(
        failure,
        "interrupted publication lost the latest recorded epoch"
    );
}

#[test]
fn destroy_returns_a_zeroed_manifest_slot() {
    let dir = Path::new("");
    let mut disk = Files::default();
    let directory = WebDirectory::new(TestHost::with_disk(disk.clone()));
    directory.close(directory.open(dir, 1).unwrap()).unwrap();
    let length = disk.len(0).unwrap();
    disk.write(0, 0, &vec![0; length as usize]).unwrap();
    disk.flush(0).unwrap();
    directory.close(directory.open(dir, 1).unwrap()).unwrap();
    directory.destroy(dir).unwrap();
    assert!(disk.present().is_empty());
    let mut new = directory.open(dir, 0).unwrap();
    new.commit(&Batch::default(), Durability::Strict).unwrap();
}

#[test]
fn older_foreign_manifest_does_not_hide_the_live_store() {
    let dir = Path::new("");
    let mut disk = Files::default();
    let directory = WebDirectory::new(TestHost::with_disk(disk.clone()));
    let mut writer = directory.open(dir, 1).unwrap();
    let before = disk.crash().resolve("-").unwrap();
    disk.write(0, 0, &[before[&0][0] ^ 1]).unwrap();
    disk.flush(0).unwrap();

    let batch = Batch::new([Operation::Put(vec![1], vec![7])]).unwrap();
    let commit = writer.commit(&batch, Durability::Strict);
    directory.close(writer).unwrap();
    let open = directory.open(dir, 1).and_then(|mut writer| {
        assert_eq!(writer.get(&[1]), Ok(Some(vec![7])));
        writer.commit(&Batch::default(), Durability::Strict)?;
        directory.close(writer)
    });
    let destroy = directory.destroy(dir);
    assert_eq!((commit, open, destroy), (Ok(()), Ok(()), Ok(())));
    assert!(disk.present().is_empty());
}

#[test]
fn fence_sees_takeover_when_the_other_slot_did_not_change() {
    let dir = Path::new("");
    let mut disk = Files::default();
    let directory = WebDirectory::new(TestHost::with_disk(disk.clone()));
    directory.close(directory.open(dir, 1).unwrap()).unwrap();
    let mut old = directory.open(dir, 2).unwrap();
    let first = Batch::new([Operation::Put(vec![1], vec![7])]).unwrap();
    old.commit(&first, Durability::Strict).unwrap();
    let before = disk.crash().resolve("-").unwrap();

    // Epoch 2 opened from slot 0. Recovery from slot 1 publishes in slot 0 again.
    disk.write(0, 0, &[before[&0][0] ^ 1]).unwrap();
    disk.flush(0).unwrap();
    let current = directory.open(dir, 3).unwrap();
    let after = disk.crash().resolve("-").unwrap();
    assert_eq!(before[&1], after[&1]);
    assert_ne!(before[&0], after[&0]);
    let stale = Batch::new([Operation::Put(vec![2], vec![8])]).unwrap();
    assert_eq!(
        old.commit(&stale, Durability::Strict),
        Err(Refusal::Superseded {
            requested: 2,
            recorded: 3,
        })
    );
    assert_eq!(
        current.get_many(&[&[1], &[2]]),
        Ok(vec![Some(vec![7]), None])
    );
    directory.close(old).unwrap();
    directory.close(current).unwrap();
    let reopened = directory.open(dir, 3).unwrap();
    assert_eq!(
        reopened.get_many(&[&[1], &[2]]),
        Ok(vec![Some(vec![7]), None])
    );
}

#[test]
fn fence_sees_takeover_after_further_publications() {
    let dir = Path::new("");
    for further in 1..=3 {
        let directory = WebDirectory::new(TestHost::default());
        let mut old = directory.open(dir, 1).unwrap();
        let recorded = 2 + further;
        for epoch in 2..=recorded {
            directory
                .close(directory.open(dir, epoch).unwrap())
                .unwrap();
        }
        assert_eq!(
            old.commit(&Batch::default(), Durability::Strict),
            Err(Refusal::Superseded {
                requested: 1,
                recorded,
            })
        );
    }
}
