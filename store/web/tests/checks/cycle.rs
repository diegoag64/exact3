use super::*;
use exact_store_api::Operation;
use exact_store_faults::{Crash, Image};
use std::time::Instant;

const DIR: &str = "";
type View = BTreeMap<Vec<u8>, Value>;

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

struct Cut {
    phase: Phase,
    crash: Crash,
    views: Vec<View>,
}

fn put(key: u8, bytes: usize) -> Operation {
    Operation::Put(vec![key], vec![key; bytes])
}

fn write(store: &mut impl Store, edits: impl IntoIterator<Item = Operation>, mode: Durability) {
    store.commit(&Batch::new(edits).unwrap(), mode).unwrap();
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
    directory.inner.options.rewrite_floor = 1;
    let disk = directory.prepare(Path::new(DIR));
    let mut store = directory.inner.open(Path::new(DIR), 1).unwrap();
    write(
        &mut store,
        [put(1, 10), put(2, 1_500), put(3, 1_500)],
        Durability::Strict,
    );
    for _ in 0..10 {
        serve(&disk, &store, true);
        if !store.maintain().unwrap() {
            // Keep unused preopened files out of the reusable contents.
            return disk.crash().resolve("-").unwrap();
        }
    }
    panic!("initial run was not published");
}

#[derive(Default)]
struct Verification {
    checked: BTreeSet<(Image, Vec<View>)>,
}

impl Verification {
    fn verify(&mut self, cut: Cut, search: (usize, usize)) -> Result<usize, Finding> {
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
            write(&mut second, [put(9, 3)], Durability::Strict);
            let image = driver.prepare(dir).crash().resolve("-").unwrap();
            let fresh = Driver::new(TestHost::with_disk(Files::from_image(image)));
            let reopened = fresh.open(dir, 1).unwrap();
            let mut expected = found;
            expected.insert(vec![9], vec![9; 3]);
            assert_eq!(rows(&reopened), Ok(expected));
        }
        Ok(count)
    }
}

fn schedule(
    image: Image,
    defect: Defect,
    fail_at: Option<usize>,
    mut probe: impl FnMut(Cut, Option<usize>) -> Result<(), Finding>,
) -> Result<(), Finding> {
    let disk = Files::from_image(image);
    if let Some(call) = fail_at {
        disk.fail_at(call, FileRefusal::NoSpace);
    }
    let mut driver = directory(TestHost::with_disk(disk.clone()), defect);
    driver.inner.options.rewrite_floor = 1;
    driver.inner.options.slice_bytes = 1200;
    let dir = Path::new(DIR);
    let mut store = driver.open(dir, 1).unwrap();
    write(
        &mut store,
        [Operation::Delete(vec![1]), put(4, 600)],
        Durability::Strict,
    );
    let mut accepted: View = [
        (vec![2], vec![2; 1_500]),
        (vec![3], vec![3; 1_500]),
        (vec![4], vec![4; 600]),
    ]
    .into_iter()
    .collect();
    let mut views = vec![accepted.clone()];
    write(&mut store, [put(5, 20)], Durability::Relaxed);
    accepted.insert(vec![5], vec![5; 20]);
    views.push(accepted.clone());
    for slice in 0..24 {
        serve(&disk, &store, false);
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
        let before = driver.host.counts.get().total() as usize;
        driver.host.trace.replace(Some(Vec::new()));
        let result = store.maintain();
        let trace = driver.host.trace.take().unwrap();
        if fail_at.is_none() {
            for (offset, crash) in trace.into_iter().enumerate() {
                probe(
                    Cut {
                        phase,
                        crash,
                        views: views.clone(),
                    },
                    Some(before + offset + 1),
                )?;
            }
        }
        let after = disk.crash();
        probe(
            Cut {
                phase,
                crash: after,
                views: views.clone(),
            },
            None,
        )?;
        if let Err(error) = result {
            assert_eq!(error, Refusal::Full);
            assert!(fail_at.is_some());
            return Ok(());
        }
        let present = disk.present();
        for &file in store.finished() {
            if present.contains(&file) {
                disk.remove(file).unwrap();
                probe(
                    Cut {
                        phase,
                        crash: disk.crash(),
                        views: views.clone(),
                    },
                    None,
                )?;
            }
        }
        if slice == 0 {
            write(&mut store, [put(6, 20)], Durability::Strict);
            accepted.insert(vec![6], vec![6; 20]);
            views = vec![accepted.clone()];
        } else if slice == 1 {
            write(&mut store, [put(7, 20)], Durability::Relaxed);
            accepted.insert(vec![7], vec![7; 20]);
            views.push(accepted.clone());
        }
        if slice <= 1 {
            probe(
                Cut {
                    phase: Phase::Commit,
                    crash: disk.crash(),
                    views: views.clone(),
                },
                None,
            )?;
        }
        if phase == Phase::Reclaim && store.retired.is_none() {
            assert!(fail_at.is_none(), "scheduled refusal did not occur");
            return Ok(());
        }
    }
    panic!("cycle failed to settle");
}

#[test]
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
fn seeded_run_before_flush() {
    assert_eq!(
        cycle_fault(Defect::RunBeforeFlush),
        Err(Finding::Open(Phase::Publish))
    );
}

#[test]
fn seeded_early_reclaim() {
    assert_eq!(
        cycle_fault(Defect::EarlyReclaim),
        Err(Finding::Open(Phase::Rewrite))
    );
}

#[test]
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
