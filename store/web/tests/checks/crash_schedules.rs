//! Crash inputs shared by the store's prefix check and the independent reader.
use exact_store_api::{Batch, Durability, Operation, Refusal, Store, Value};
use exact_store_faults::{
    generated, Crash, Durability as CrashDurability, Edit, Files, Image, Step,
};
use exact_store_files::{FileInventory, FileRequests, Refusal as FileRefusal};
use std::{collections::BTreeMap, vec, vec::Vec};

use CrashDurability::{Relaxed, Strict};

fn edit(key: u8) -> Vec<Edit> {
    vec![Edit::Put(vec![key], vec![key])]
}

pub fn log_scripts(seeds: u64) -> impl Iterator<Item = (u64, Vec<Step>)> {
    (0..seeds)
        .map(|seed| {
            let mut script = generated(seed, 8);
            script.insert(4, Step::Takeover(42));
            script.insert(5, Step::Stale(Strict, edit(20)));
            (seed, script)
        })
        .chain([true, false].map(|must_refuse| {
            let mut script = vec![Step::Commit(Strict, edit(1))];
            if must_refuse {
                script.extend([
                    Step::Commit(
                        Relaxed,
                        vec![Edit::Put(vec![2], vec![2; 8192]), Edit::Delete(vec![1])],
                    ),
                    Step::Commit(Strict, vec![]),
                    Step::Commit(Strict, edit(3)),
                ]);
            }
            script.push(Step::Corrupt {
                commit: 1,
                file: 2,
                offset: 4131,
                bit: 0,
                must_refuse,
            });
            (17, script)
        }))
}

pub fn initialization_refusals(
    calls: usize,
    mut open: impl FnMut(&Files) -> Result<(), Refusal>,
    mut visit: impl FnMut(Image, usize, &str),
) -> usize {
    let mut count = 0;
    for call in 1..=calls {
        let disk = Files::default();
        disk.fail_at(call, FileRefusal::NoSpace);
        assert_eq!(open(&disk), Err(Refusal::Full), "call {call}");
        for (image, choices) in disk.crash().states(17, 96, 16).images {
            count += 1;
            visit(image, call, &choices);
        }
    }
    count
}

pub fn destroy_cuts(
    image: &Image,
    cuts: Vec<Crash>,
    mut destroy: impl FnMut(&Files) -> Result<(), Refusal>,
    mut visit: impl FnMut(Image),
) -> usize {
    let mut count = 0;
    for (index, cut) in cuts.into_iter().enumerate() {
        let disk = Files::from_image(image.clone());
        disk.fail_at(index + 1, FileRefusal::NoSpace);
        assert_eq!(destroy(&disk), Err(Refusal::Full));
        for crash in [cut, disk.crash()] {
            for image in crash.states(17, 96, 16).images.into_keys() {
                count += 1;
                visit(image);
            }
        }
    }
    count
}

pub type View = BTreeMap<Vec<u8>, Value>;

pub struct Cut<P> {
    pub phase: P,
    pub crash: Crash,
    pub views: Vec<View>,
}

pub struct Slice<P> {
    pub phase: P,
    pub before: usize,
    pub cuts: Vec<Crash>,
    pub result: Result<bool, Refusal>,
    pub reclaimed: bool,
    pub frozen: bool,
}

pub fn write(store: &mut impl Store, edits: impl IntoIterator<Item = Operation>, mode: Durability) {
    store.commit(&Batch::new(edits).unwrap(), mode).unwrap();
}

pub fn serve(disk: &Files, requests: &impl FileRequests, remove: bool) {
    let present = disk.present();
    if remove {
        for &file in requests.finished() {
            if present.contains(&file) {
                disk.remove(file).unwrap();
            }
        }
    }
    for &file in requests.needed() {
        if !present.contains(&file) {
            disk.create(file).unwrap();
        }
    }
}

pub fn cycle_key(byte: u8) -> Vec<u8> {
    vec![byte; 40]
}

pub fn cycle_put(byte: u8, bytes: usize) -> Operation {
    Operation::Put(cycle_key(byte), vec![byte; bytes])
}

fn starting_rows() -> impl Iterator<Item = (Vec<u8>, Value)> {
    (1..=7).map(|byte| {
        (
            cycle_key(byte),
            vec![byte; if byte == 1 || byte == 7 { 5_003 } else { 1_500 }],
        )
    })
}

pub fn run_source<S: Store + FileRequests>(
    disk: &Files,
    mut store: S,
    check: impl FnOnce(&S),
) -> Image {
    write(
        &mut store,
        starting_rows().map(|(key, value)| Operation::Put(key, value)),
        Durability::Strict,
    );
    for _ in 0..10 {
        serve(disk, &store, true);
        if !store.maintain().unwrap() {
            check(&store);
            return disk.crash().resolve("-").unwrap();
        }
    }
    panic!("initial run was not published");
}

pub fn maintenance_cycle<S: Store + FileRequests, P: Copy, E>(
    disk: &Files,
    mut store: S,
    failing: bool,
    commit_phase: P,
    mut maintain: impl FnMut(&mut S) -> Slice<P>,
    mut visit: impl FnMut(Cut<P>, Option<usize>) -> Result<(), E>,
) -> Result<(), E> {
    let mut accepted: View = starting_rows().collect();
    let replacement = vec![90; 6_503];
    write(
        &mut store,
        [
            Operation::Put(cycle_key(1), replacement.clone()),
            Operation::Delete(cycle_key(2)),
            cycle_put(8, 600),
        ],
        Durability::Strict,
    );
    accepted.insert(cycle_key(1), replacement);
    accepted.remove(&cycle_key(2));
    accepted.insert(cycle_key(8), vec![8; 600]);
    let mut views = vec![accepted.clone()];
    visit(
        Cut {
            phase: commit_phase,
            crash: disk.crash(),
            views: views.clone(),
        },
        None,
    )?;
    write(&mut store, [cycle_put(9, 20)], Durability::Relaxed);
    accepted.insert(cycle_key(9), vec![9; 20]);
    views.push(accepted.clone());
    let mut interleaved = 0;
    for _ in 0..96 {
        serve(disk, &store, false);
        let Slice {
            phase,
            before,
            cuts,
            result,
            reclaimed,
            frozen,
        } = maintain(&mut store);
        let mut visit_here = |phase, crash, call| {
            visit(
                Cut {
                    phase,
                    crash,
                    views: views.clone(),
                },
                call,
            )
        };
        if !failing {
            for (offset, crash) in cuts.into_iter().enumerate() {
                visit_here(phase, crash, Some(before + offset + 1))?;
            }
        }
        visit_here(phase, disk.crash(), None)?;
        if let Err(error) = result {
            assert_eq!(error, Refusal::Full);
            assert!(failing);
            return Ok(());
        }
        let present = disk.present();
        for &file in store.finished() {
            if present.contains(&file) {
                disk.remove(file).unwrap();
                visit_here(phase, disk.crash(), None)?;
            }
        }
        if reclaimed {
            assert_eq!(interleaved, 2);
            assert!(!failing, "scheduled refusal did not occur");
            return Ok(());
        }
        if !frozen || interleaved == 2 {
            continue;
        }
        if interleaved == 0 {
            write(
                &mut store,
                [Operation::Delete(cycle_key(1)), cycle_put(10, 20)],
                Durability::Strict,
            );
            accepted.remove(&cycle_key(1));
            accepted.insert(cycle_key(10), vec![10; 20]);
            views.clear();
        } else {
            write(&mut store, [cycle_put(11, 20)], Durability::Relaxed);
            accepted.insert(cycle_key(11), vec![11; 20]);
        }
        interleaved += 1;
        views.push(accepted.clone());
        visit(
            Cut {
                phase: commit_phase,
                crash: disk.crash(),
                views: views.clone(),
            },
            None,
        )?;
    }
    panic!("cycle failed to settle");
}
