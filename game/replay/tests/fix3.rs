use super::acceptance::{event, Quiet};
use super::*;
use exact_game_core::{Identity, InputKind, Sim, Tick};
use std::{cell::Cell, rc::Rc};

const HASH_INTERVAL_CEILING: u64 = 64;
const FOLD_STEPS_PER_BYTE: u64 = 1;

fn recorded(ticks: u64, changed: Option<u64>) -> Capsule {
    let mut sim = Sim::new::<Quiet>(1, 9, Identity::default()).unwrap();
    let mut recorder = Recorder::start(&sim, HASH_INTERVAL_CEILING).unwrap();
    recorder.checkpoints_every(HASH_INTERVAL_CEILING);
    for tick in 0..ticks {
        if changed == Some(tick) {
            sim.input(event(tick, 0, InputKind::Pressed("unused".into())))
                .unwrap();
        }
        sim.step(1);
        recorder.observe(&sim).unwrap();
    }
    recorder.finish().unwrap()
}

// A release build has no seeded reader, so the update fills nothing there.
#[allow(clippy::needless_update)]
fn counted_decode(
    bytes: &[u8],
    fault: Fault,
    stop_after_folds: Option<u64>,
) -> (Result<Capsule, Error>, u64) {
    let folds = Rc::new(Cell::new(0));
    let result = Capsule::decode_with(
        bytes,
        crate::codec::CodecOptions {
            fault,
            folds: Some(folds.clone()),
            stop_after_folds,
            ..Default::default()
        },
    );
    (result, folds.get())
}

fn crafted_gap(boundary: bool) -> Vec<u8> {
    let mut capsule = recorded(0, None);
    let end = 1_u64 << 62;
    capsule.header.end_tick = Tick(end);
    capsule.header.hash_every = end + u64::from(!boundary);
    capsule.records = boundary
        .then_some(Record {
            tick: Tick(end - 1),
            frames: vec![],
            hash: Some(0),
            emitted: Some(0),
            chain: 1,
        })
        .into_iter()
        .collect();
    capsule.checkpoints.clear();
    capsule.original = None;
    capsule.encode()
}

fn crafted_gaps_are_bounded(fault: Fault) -> bool {
    [false, true].into_iter().all(|boundary| {
        let bytes = crafted_gap(boundary);
        let (result, folds) = counted_decode(&bytes, fault, Some(1));
        result.is_err_and(|e| e.to_string().contains("64") && e.to_string().contains("ceiling"))
            && folds == 0
    })
}

#[test]
fn crafted_gaps_are_refused_before_folding() {
    assert!(crafted_gaps_are_bounded(Fault::None));
    assert!(!crafted_gaps_are_bounded(Fault::IgnoreFoldBound));
}

#[test]
fn ceiling_capsule_decodes_and_decode_work_is_paid_by_bytes() {
    for ticks in [600, 16_000] {
        let capsule = recorded(ticks, None);
        let bytes = capsule.encode();
        let (decoded, folds) = counted_decode(&bytes, Fault::None, None);
        decoded.unwrap();
        assert_eq!(capsule.header.hash_every, HASH_INTERVAL_CEILING);
        assert_eq!(folds, ticks);
        assert!(folds <= bytes.len() as u64 * FOLD_STEPS_PER_BYTE);
    }
}

#[test]
fn search_fold_work_is_paid_by_capsule_bytes() {
    for ticks in [600, 16_000] {
        let a = recorded(ticks, None);
        let b = recorded(ticks, Some(7));
        let byte_budget = (a.encode().len() + b.encode().len()) as u64 * FOLD_STEPS_PER_BYTE;
        let found = first_divergence::<Quiet>(&a, &b, Identity::default())
            .unwrap()
            .unwrap();
        assert_eq!(found.tick, Tick(7));
        assert!(found.ticks_folded <= byte_budget);
    }
}
