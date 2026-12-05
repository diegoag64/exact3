use super::*;
use crate::TargetKind;
use exact_game_host::FrameClock;

// Resolve in submission order as an offline oracle, while callbacks arrive in generated order.
fn sequence(seed: u64) {
    use Presentation::*;
    let mut rng = seed;
    let mut roll = |n| {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
        (rng >> 32) % n
    };
    let mut ledger = Ledger::default();
    let mut history = Vec::new();
    let mut readings = Vec::new();
    let mut expected = Vec::new();
    let mut expected_counts = Outcomes::default();
    let mut stamps = Vec::new();
    let mut id = 0;
    for round in 0..64 {
        let mut due = Vec::new();
        for _ in 0..1 + roll(MAX_PICTURES as u64) {
            id += 1;
            let stamp = HostTime(id);
            ledger.accept(stamp);
            ledger.admitted(1);
            stamps.push(stamp);
            if roll(4) == 0 {
                continue;
            } // Only commands were submitted.
            let update = FrameTiming {
                kind: TargetKind::Display,
                clock: FrameClock {
                    began: stamp,
                    target: HostTime(id + 1),
                    period: 1,
                },
            };
            let outcome = match roll(5) {
                0 | 1 => Presented { at: id + 7 },
                2 => NotReported,
                _ => PresentSkipped,
            };
            history.push((SubmissionId(id), update, outcome.clone()));
            ledger.picture(SubmissionId(id), update, Some(0), SurfaceId(1));
            ledger.commit(SubmissionId(id), |_| u64::MAX);
            match outcome {
                Presented { at } => {
                    expected_counts.presented += 1;
                    expected.extend(stamps.drain(..).map(|s| (s, HostTime(at))));
                }
                NotReported => {
                    expected_counts.not_reported += 1;
                    expected_counts.unmeasured += stamps.len() as u64;
                    stamps.clear();
                }
                PresentSkipped => expected_counts.skipped += 1,
            }
            due.push((SubmissionId(id), outcome));
        }
        while !due.is_empty() {
            let i = roll(due.len() as u64) as usize;
            let (id, outcome) = due.swap_remove(i);
            let mut emit = |r| readings.push(r);
            assert!(ledger.answer(id, outcome.clone(), &mut emit).is_some());
            assert!(ledger.answer(id, outcome, &mut emit).is_none());
        }
        let retained = ledger.accepted.len()
            + ledger.waiting.len()
            + ledger
                .pictures
                .iter()
                .map(|p| p.stamps.len())
                .sum::<usize>();
        assert!(
            retained <= MAX_STAMPS && ledger.pictures.len() <= MAX_PICTURES,
            "bound seed {seed} round {round}"
        );
    }
    let mut actual: Vec<_> = readings
        .iter()
        .filter_map(|r| match r {
            Reading::Input { stamp, shown } => Some((*stamp, *shown)),
            _ => None,
        })
        .collect();
    actual.sort_by_key(|s| s.0);
    assert_eq!(actual, expected, "shown stamp pairs, seed {seed}");
    assert_eq!(
        ledger.counts, expected_counts,
        "outcome counts, seed {seed}"
    );
    let mut pictures: Vec<_> = readings
        .into_iter()
        .filter_map(|r| match r {
            Reading::Picture {
                id,
                update,
                outcome,
            } => Some((id, update, outcome)),
            _ => None,
        })
        .collect();
    pictures.sort_by_key(|p| p.0 .0);
    assert_eq!(pictures, history, "submission answers, seed {seed}");
}

#[test]
fn generated_pictures_answer_once_in_every_order() {
    for seed in 1..=16 {
        sequence(seed);
    }
}

#[test]
fn partial_admission_drains_oldest_stamps_first() {
    let mut ledger = Ledger::default();
    ledger.accept(HostTime(300));
    ledger.accept(HostTime(100));
    ledger.accept(HostTime(200));
    ledger.admitted(1);
    let update = FrameTiming {
        kind: TargetKind::Display,
        clock: FrameClock {
            began: HostTime(300),
            target: HostTime(316),
            period: 16,
        },
    };
    ledger.picture(SubmissionId(1), update, Some(0), SurfaceId(1));
    ledger.commit(SubmissionId(1), |_| u64::MAX);
    let mut seen = Vec::new();
    ledger.answer(SubmissionId(1), Presentation::Presented { at: 400 }, |r| {
        if let Reading::Input { stamp, shown } = r {
            seen.push((stamp, shown));
        }
    });
    assert_eq!(seen, vec![(HostTime(100), HostTime(400))]);
    assert_eq!(
        ledger.accepted.iter().copied().collect::<Vec<_>>(),
        vec![HostTime(200), HostTime(300)]
    );
}
