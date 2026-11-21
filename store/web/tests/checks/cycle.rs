use super::crash_schedules::{self, cycle_key, cycle_put, write, Cut, Slice, View};
use super::*;
use exact_store_faults::Image;
use std::time::Instant;

const DIR: &str = "";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    Freeze,
    Rewrite,
    Publish,
    Reclaim,
    Commit,
}

#[derive(Debug, Eq, PartialEq)]
enum Finding {
    Open(Phase),
    Rows(Phase),
}

fn rows(store: &impl Store) -> Result<View, Refusal> {
    let mut rows = View::new();
    store.range(ALL, &mut |key, value| {
        rows.insert(key.to_vec(), value.to_vec());
        true
    })?;
    Ok(rows)
}

fn source() -> Image {
    let mut directory = Driver::new(TestHost::default());
    directory.inner.options.freeze_bytes = 1;
    let disk = directory.prepare(Path::new(DIR));
    let store = directory.inner.open(Path::new(DIR), 1).unwrap();
    crash_schedules::run_source(&disk, store, |store| {
        let run = store.runs.first().unwrap();
        assert!(run.blocks(&mut *store.files.borrow_mut()).len() >= 5);
        assert_eq!(store.get(&cycle_key(1)), Ok(Some(vec![1; 5_003])));
    })
}

#[derive(Default)]
struct Verification {
    checked: BTreeSet<(Image, Vec<View>)>,
}

impl Verification {
    fn verify(&mut self, cut: Cut<Phase>, search: (usize, usize)) -> Result<usize, Finding> {
        let states = cut.crash.states(17, search.0, search.1);
        let count = states.images.len();
        let dir = Path::new(DIR);
        for (image, _) in states.images {
            if !self.checked.insert((image.clone(), cut.views.clone())) {
                continue;
            }
            let driver = Driver::new(TestHost::with_disk(Files::from_image(image)));
            let first = driver.open(dir, 1).map_err(|_| Finding::Open(cut.phase))?;
            let found = rows(&first).map_err(|_| Finding::Open(cut.phase))?;
            if !cut.views.contains(&found) {
                return Err(Finding::Rows(cut.phase));
            }
            driver.close(first).unwrap();
            let mut second = driver.open(dir, 1).map_err(|_| Finding::Open(cut.phase))?;
            assert_eq!(found, rows(&second).unwrap());
            write(&mut second, [cycle_put(12, 3)], Durability::Strict);
            let image = driver.prepare(dir).crash().resolve("-").unwrap();
            let fresh = Driver::new(TestHost::with_disk(Files::from_image(image)));
            let reopened = fresh.open(dir, 1).unwrap();
            let mut expected = found;
            expected.insert(cycle_key(12), vec![12; 3]);
            assert_eq!(rows(&reopened), Ok(expected));
        }
        Ok(count)
    }
}

fn schedule(
    image: Image,
    defect: Defect,
    fail_at: Option<usize>,
    probe: impl FnMut(Cut<Phase>, Option<usize>) -> Result<(), Finding>,
) -> Result<(), Finding> {
    let disk = Files::from_image(image);
    if let Some(call) = fail_at {
        disk.fail_at(call, FileRefusal::NoSpace);
    }
    let mut driver = directory(TestHost::with_disk(disk.clone()), defect);
    driver.inner.options.freeze_bytes = 1;
    driver.inner.options.slice_bytes = 1200;
    let dir = Path::new(DIR);
    let store = driver.open(dir, 1).unwrap();
    crash_schedules::maintenance_cycle(
        &disk,
        store,
        fail_at.is_some(),
        Phase::Commit,
        |store| {
            let phase = if store.retired.is_some() {
                Phase::Reclaim
            } else if let Some(rewrite) = &store.rewrite {
                if rewrite.ready().is_some() {
                    Phase::Publish
                } else {
                    Phase::Rewrite
                }
            } else {
                Phase::Freeze
            };
            let prior = (store.state, store.log.end, store.log.through);
            let before = driver.host.counts.get().total() as usize;
            driver.host.trace.replace(Some(Vec::new()));
            // A flush drops a put under a delete only where it takes the put's run, which
            // the policy leaves to a full list: the seed's cycle takes the newest run.
            if defect == Defect::KeepDeleted {
                store.choose_job(super::Chosen::Flush(1));
            }
            let result = store.maintain();
            let cuts = driver.host.trace.take().unwrap();
            if phase == Phase::Freeze && result.is_err() {
                assert_eq!((store.state, store.log.end, store.log.through), prior);
            }
            let reclaimed = phase == Phase::Reclaim && store.retired.is_none();
            Slice {
                phase,
                before,
                cuts,
                result,
                reclaimed,
                frozen: store.state.frozen.is_some(),
            }
        },
        probe,
    )
}

#[test]
#[ignore = "hourly: a crash and a refusal at every call of a maintenance cycle"]
fn every_maintenance_call_can_crash_or_refuse() {
    let instant = Instant::now();
    let image = source();
    let mut calls = Vec::new();
    let mut images = 0;
    let mut refusal_images = 0;
    let mut verifier = Verification::default();
    schedule(image.clone(), Defect::None, None, |cut, call| {
        if let Some(call) = call {
            calls.push((cut.phase, call));
        }
        images += verifier.verify(cut, (12, 3))?;
        Ok(())
    })
    .unwrap();
    for &(_, call) in &calls {
        schedule(image.clone(), Defect::None, Some(call), |cut, _| {
            refusal_images += verifier.verify(cut, (1, 0))?;
            Ok(())
        })
        .unwrap();
    }
    for phase in [Phase::Freeze, Phase::Rewrite, Phase::Publish] {
        assert!(calls.iter().any(|(found, _)| *found == phase));
    }
    assert!(images >= 30);
    println!("cycle: {images} crash images, {} file refusals, {refusal_images} refusal/replay images, {} distinct reopens, {:?} wall; {calls:?}", calls.len(), verifier.checked.len(), instant.elapsed());
}

fn cycle_fault(defect: Defect) -> Result<(), Finding> {
    let mut verifier = Verification::default();
    schedule(source(), defect, None, |cut, _| {
        verifier.verify(cut, (12, 3))?;
        Ok(())
    })
}

#[test]
#[ignore = "hourly: a seeded maintenance cycle"]
fn seeded_run_before_flush() {
    assert_eq!(
        cycle_fault(Defect::RunBeforeFlush),
        Err(Finding::Open(Phase::Publish))
    );
}

#[test]
#[ignore = "hourly: a seeded maintenance cycle"]
fn seeded_early_reclaim() {
    assert_eq!(
        cycle_fault(Defect::EarlyReclaim),
        Err(Finding::Open(Phase::Rewrite))
    );
}

#[test]
#[ignore = "hourly: a seeded maintenance cycle"]
fn seeded_deleted_key_in_run() {
    assert_eq!(
        cycle_fault(Defect::KeepDeleted),
        Err(Finding::Rows(Phase::Publish))
    );
}

#[test]
fn seeded_frozen_key_lost_in_run() {
    assert_eq!(
        cycle_fault(Defect::DropFrozen),
        Err(Finding::Rows(Phase::Publish))
    );
}

#[test]
fn seeded_commit_in_unnamed_log() {
    assert_eq!(
        cycle_fault(Defect::UnnamedLog),
        Err(Finding::Rows(Phase::Commit))
    );
}

#[test]
fn seeded_freeze_publishes_without_flushing_the_old_log() {
    let result = cycle_fault(Defect::FreezeWithoutOldFlush);
    println!("{result:?}");
    assert_eq!(result, Err(Finding::Open(Phase::Freeze)));
}

#[test]
fn unfinished_run_flush_cannot_publish_a_replacement() {
    let dir = Path::new(DIR);
    let value = vec![17; 1_200_000];
    for refuse in [false, true] {
        let driver = Driver::new(TestHost::default());
        let disk = driver.prepare(dir);
        let mut store = driver.open(dir, 1).unwrap();
        let batch = Batch::new([exact_store_api::Operation::Put(vec![1], value.clone())]).unwrap();
        store.commit(&batch, Durability::Strict).unwrap();
        let limit = (1 << 20) - store.options.slice_bytes as u64;
        for _ in 0..40 {
            if store
                .rewrite
                .as_ref()
                .is_some_and(|run| run.offset >= limit)
            {
                break;
            }
            serve(&disk, &store, true);
            assert_eq!(store.maintain(), Ok(true));
        }
        let run = store.rewrite.as_ref().unwrap();
        assert!((limit..1 << 20).contains(&run.offset));
        let remaining = (1 << 20) - run.offset;
        let abandoned = run.file;
        let manifest = store.state;
        let needed = store.needed().to_vec();
        let before = driver.host.counts.get();
        let reason = "replacement run flush refused";
        if refuse {
            disk.fail_at(
                before.total() as usize + 6,
                FileRefusal::Host(reason.into()),
            );
        }
        let expected = if refuse {
            Err(Refusal::HostFailure(reason.into()))
        } else {
            Ok(true)
        };
        assert_eq!(store.maintain(), expected);
        let after = driver.host.counts.get();
        assert_eq!(
            (after.writes - before.writes, after.flushes - before.flushes),
            (1, 1)
        );
        assert_eq!(after.written_bytes - before.written_bytes, remaining);
        assert_eq!(store.state, manifest);
        assert_eq!(store.needed(), needed);
        assert!(store.finished().is_empty());

        let crashed = Files::from_image(disk.crash().resolve("-").unwrap());
        let reopened = Driver::new(TestHost::with_disk(crashed.clone()));
        let mut store = reopened.open(dir, 1).unwrap();
        assert_eq!(store.state, manifest);
        assert_ne!(store.rewrite.as_ref().unwrap().file, abandoned);
        assert_eq!(store.get(&[1]).unwrap().as_deref(), Some(value.as_slice()));
        for _ in 0..64 {
            serve(&crashed, &store, true);
            if !store.maintain().unwrap() {
                break;
            }
        }
        assert!(!store.owes_work());
        assert_eq!(store.get(&[1]).unwrap().as_deref(), Some(value.as_slice()));
    }
}
