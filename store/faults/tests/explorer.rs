mod log;

use exact_store_faults::{explore, replay, Durability::*, Edit, Limits, Rule, Step};
use log::{Defect, Log};

const LIMITS: Limits = Limits {
    exhaustive: 96,
    samples: 16,
};

fn put(key: u8) -> Vec<Edit> {
    vec![Edit::Put(vec![key], vec![key])]
}

fn reject<const DEFECT: u8>(rule: Rule, script: &[Step]) {
    explore::<Correct>(17, script, LIMITS).expect("the control log must pass the same script");
    let finding =
        explore::<Log<DEFECT>>(17, script, LIMITS).expect_err("explorer accepted the seeded log");
    println!("{finding} {:?}", finding.report);
    assert_eq!(finding.rule, rule);
    assert_eq!(
        replay::<Log<DEFECT>>(script, &finding.line).unwrap().line,
        finding.line
    );
}

#[test]
fn seeded_early_ack() {
    reject::<{ Defect::EarlyAck as u8 }>(Rule::Strict, &[Step::Commit(Strict, put(1))]);
}

#[test]
fn seeded_shared_unit() {
    reject::<{ Defect::SharedUnit as u8 }>(
        Rule::Strict,
        &[Step::Commit(Strict, put(1)), Step::Commit(Relaxed, put(2))],
    );
}

#[test]
fn seeded_checksum() {
    reject::<{ Defect::Checksum as u8 }>(
        Rule::WholePrefix,
        &[
            Step::Commit(Strict, put(1)),
            Step::Corrupt {
                commit: 1,
                file: 2,
                offset: 4131,
                bit: 0,
                must_refuse: false,
            },
        ],
    );
}

#[test]
fn seeded_stop_at_bad() {
    reject::<{ Defect::StopAtBad as u8 }>(
        Rule::Refusal,
        &[
            Step::Commit(Strict, put(1)),
            Step::Commit(Strict, put(2)),
            Step::Corrupt {
                commit: 1,
                file: 2,
                offset: 4131,
                bit: 0,
                must_refuse: true,
            },
        ],
    );
}

#[test]
fn seeded_skip_hole() {
    reject::<{ Defect::SkipHole as u8 }>(
        Rule::WholePrefix,
        &[
            Step::Commit(Relaxed, vec![Edit::Put(vec![1], vec![1; 4057])]),
            Step::Commit(Relaxed, put(2)),
        ],
    );
}

#[test]
fn seeded_stale_writer() {
    reject::<{ Defect::StaleWriter as u8 }>(
        Rule::Fence,
        &[
            Step::Commit(Strict, put(1)),
            Step::Takeover(2),
            Step::Stale(Strict, put(2)),
        ],
    );
}

type Correct = Log<{ Defect::None as u8 }>;

fn measure(seeds: u64, limits: Limits) {
    use exact_store_faults::{generated, Report};
    use std::time::Instant;

    let start = Instant::now();
    let mut total = Report::default();
    let mut scripts = Vec::new();
    for seed in 0..seeds {
        let mut script = generated(seed, 8);
        script.insert(4, Step::Takeover(42));
        script.insert(5, Step::Stale(Strict, put(20)));
        scripts.push((seed, script));
    }
    scripts.push((
        17,
        vec![
            Step::Commit(Strict, put(1)),
            Step::Commit(
                Relaxed,
                vec![Edit::Put(vec![2], vec![2; 8192]), Edit::Delete(vec![1])],
            ),
            Step::Commit(Strict, vec![]),
            Step::Commit(Strict, put(3)),
            Step::Corrupt {
                commit: 1,
                file: 2,
                offset: 4131,
                bit: 0,
                must_refuse: true,
            },
        ],
    ));
    scripts.push((
        17,
        vec![
            Step::Commit(Strict, put(1)),
            Step::Corrupt {
                commit: 1,
                file: 2,
                offset: 4131,
                bit: 0,
                must_refuse: false,
            },
        ],
    ));
    for (seed, script) in scripts {
        let report = explore::<Correct>(seed, &script, limits)
            .unwrap_or_else(|finding| panic!("{finding} {:?}", finding.report));
        total.exhaustive_states += report.exhaustive_states;
        total.sampled_states += report.sampled_states;
        total.exhaustive_points += report.exhaustive_points;
        total.sampled_points += report.sampled_points;
    }
    println!(
        "passing log over {seeds} seeds and two scripts: {total:?}, {:?} wall",
        start.elapsed()
    );
    assert!(
        total.exhaustive_states >= 12 && total.sampled_states >= 8,
        "{total:?}"
    );
}

#[test]
fn formatted_log_survives() {
    measure(2, LIMITS);
}

#[test]
#[ignore = "longer crash search"]
fn hourly_formatted_log_survives() {
    measure(
        64,
        Limits {
            exhaustive: 1024,
            samples: 64,
        },
    );
}

#[test]
fn seeded_recovery_drops_one_edit() {
    let script = [Step::Commit(
        Strict,
        vec![Edit::Put(vec![1], vec![1]), Edit::Put(vec![2], vec![2])],
    )];
    reject::<{ Defect::DropLastEdit as u8 }>(Rule::WholePrefix, &script);
}

#[test]
fn seeded_recovery_mutates_before_refusing() {
    let script = [
        Step::Commit(Strict, put(1)),
        Step::Commit(Strict, put(2)),
        Step::Corrupt {
            commit: 1,
            file: 2,
            offset: 4131,
            bit: 0,
            must_refuse: true,
        },
    ];
    reject::<{ Defect::RefuseAfterEdit as u8 }>(Rule::Refusal, &script);
}

#[test]
fn refused_flush_and_torn_tail_keep_visible_state_atomic() {
    use exact_store_faults::{Files, Subject, UNIT};
    use exact_store_files::{FileLayer, Refusal};

    let mut files = Files::default();
    let mut log = Correct::open(files.clone(), 1).unwrap();
    log.commit(Strict, &put(1)).unwrap();
    let before = log.entries();
    // Three calls per commit: check the owner, write, then flush.
    files.fail_at(14, Refusal::Host("flush refused".into()));
    assert_eq!(
        log.commit(Strict, &put(2)),
        Err(Refusal::Host("flush refused".into()))
    );
    assert_eq!(log.entries(), before);
    let crash = files.crash();
    for choices in ["-", "0:1", "0:2"] {
        let reopened =
            Correct::open(Files::from_image(crash.resolve(choices).unwrap()), 2).unwrap();
        let expected = if choices == "0:1" {
            vec![(vec![1], vec![1]), (vec![2], vec![2])]
        } else {
            before.clone()
        };
        assert_eq!(reopened.entries(), expected);
    }

    // Persist a torn, checksum-invalid suffix inside the final accepted unit.
    files.truncate(2, (UNIT + 40) as u64).unwrap();
    files.write(2, (UNIT + 40) as u64, &[0xff]).unwrap();
    files.flush(2).unwrap();
    let mut reopened = Files::from_image(files.crash().resolve("-").unwrap());
    assert_eq!(
        Correct::open(reopened.clone(), 2).unwrap().entries(),
        before
    );
    let mut byte = [0xff];
    reopened.read(2, (UNIT + 40) as u64, &mut byte).unwrap();
    assert_eq!(byte, [0]);
}

#[test]
fn seeded_payload_cannot_masquerade_as_a_flushed_through_record() {
    use exact_store_faults::{Files, Subject, UNIT};
    use exact_store_files::FileLayer;

    let value = log::boundary_lookalike();
    let edits = [Edit::Put(vec![1], value.clone())];
    let mut files = Files::default();
    Log::<{ Defect::UnframedContinuation as u8 }>::open(files.clone(), 1)
        .unwrap()
        .commit(Relaxed, &edits)
        .unwrap();
    let start = UNIT + 28 + 6 + 1 + value.len() - 32;
    let mut embedded = [0; 32];
    assert_eq!(start, 2 * UNIT);
    assert_eq!(start % UNIT, 0);
    files.read(2, start as u64, &mut embedded).unwrap();
    assert_eq!(embedded, value[value.len() - embedded.len()..]);

    let script = [Step::Commit(Relaxed, edits.into())];
    let report = explore::<Correct>(17, &script, LIMITS)
        .unwrap_or_else(|finding| panic!("{finding} {:?}", finding.report));
    assert!(report.exhaustive_states >= 4, "{report:?}");
    reject::<{ Defect::UnframedContinuation as u8 }>(Rule::Refusal, &script);
}

#[test]
fn seeded_retry_in_place() {
    use exact_store_faults::{Files, Subject};
    use exact_store_files::Refusal;

    let files = Files::default();
    let mut writer = Correct::open(files.clone(), 1).unwrap();
    files.fail_at(11, Refusal::Host("flush refused".into()));
    let long = log::retry_lookalike();
    assert_eq!(
        writer.commit(Strict, &long),
        Err(Refusal::Host("flush refused".into()))
    );
    assert!(
        writer.commit(Strict, &put(1)).is_err(),
        "writer reused the refused offset"
    );
    for call in [
        exact_store_faults::Call::Flush,
        exact_store_faults::Call::Write,
    ] {
        let script = [
            Step::Refuse(call, Strict, long.clone()),
            Step::Commit(Strict, put(1)),
            Step::Commit(Strict, put(2)),
        ];
        reject::<{ Defect::RetryInPlace as u8 }>(Rule::Refusal, &script);
    }
}

#[test]
fn retry_sequence_recovers_both_real_commits() {
    use exact_store_faults::{Files, Subject, UNIT};
    use exact_store_files::{FileLayer, Refusal};

    type Retry = Log<{ Defect::RetryInPlace as u8 }>;
    let mut files = Files::default();
    let mut writer = Retry::open(files.clone(), 1).unwrap();
    files.fail_at(11, Refusal::Host("flush refused".into()));
    let long = log::retry_lookalike();
    assert!(writer.commit(Strict, &long).is_err());
    let [Edit::Put(_, value)] = long.as_slice() else {
        unreachable!()
    };
    let mut embedded = [0; 32];
    files.read(2, (UNIT + 40) as u64, &mut embedded).unwrap();
    assert_eq!(embedded.as_slice(), value);
    writer.commit(Strict, &put(1)).unwrap();
    writer.commit(Strict, &put(2)).unwrap();
    let crashed = Files::from_image(files.crash().resolve("-").unwrap());
    assert_eq!(
        Correct::open(crashed, 2).unwrap().entries(),
        vec![(vec![1], vec![1]), (vec![2], vec![2])]
    );
}

#[test]
fn seeded_recovery_erases_the_log() {
    let script = [Step::Commit(Strict, put(1))];
    reject::<{ Defect::DestroyOnOpen as u8 }>(Rule::Strict, &script);
}

#[test]
fn recovery_reports_a_refused_repair_and_preserves_the_prefix() {
    use exact_store_faults::{Files, OpenError, Subject, UNIT};
    use exact_store_files::{FileLayer, Refusal};

    let mut files = Files::default();
    let mut writer = Correct::open(files.clone(), 1).unwrap();
    writer.commit(Strict, &put(1)).unwrap();
    files.write(2, (UNIT + 40) as u64, &[0xff]).unwrap();
    files.flush(2).unwrap();
    let mut files = Files::from_image(files.crash().resolve("-").unwrap());
    files.fail_at(6, Refusal::Host("flush refused".into()));
    assert!(matches!(Correct::open(files.clone(), 2),
        Err(OpenError::Repair(Refusal::Host(reason))) if reason == "flush refused"));
    assert_eq!(files.len(2), Ok((2 * UNIT) as u64));
    let mut fence = [0; 8];
    files.read(0, 0, &mut fence).unwrap();
    assert_eq!(u64::from_le_bytes(fence), 1);
    for (image, _) in files.crash().states(0, 96, 16).images {
        let reopened = Correct::open(Files::from_image(image), 2).unwrap();
        assert_eq!(reopened.entries(), writer.entries());
    }
}

#[test]
fn seeded_corruption_erases_an_earlier_group() {
    let script = [
        Step::Commit(Strict, put(1)),
        Step::Commit(Strict, put(2)),
        Step::Corrupt {
            commit: 2,
            file: 2,
            offset: 8227,
            bit: 0,
            must_refuse: false,
        },
    ];
    reject::<{ Defect::EmptyOnDamage as u8 }>(Rule::Strict, &script);
    reject::<{ Defect::RefuseAnyDamage as u8 }>(Rule::Refusal, &script);
}

#[test]
fn seeded_takeover_resurrects_a_relaxed_commit() {
    use exact_store_faults::{Files, Subject};

    let script = [
        Step::Commit(Strict, put(1)),
        Step::Commit(Relaxed, put(2)),
        Step::Takeover(42),
    ];
    reject::<{ Defect::ForgetOnTakeover as u8 }>(Rule::WholePrefix, &script);

    let files = Files::default();
    let mut first = Correct::open(files.clone(), 1).unwrap();
    first.commit(Strict, &put(1)).unwrap();
    first.commit(Relaxed, &put(2)).unwrap();
    let lost_relaxed = Files::from_image(files.crash().resolve("-").unwrap());
    let new = Correct::open(lost_relaxed.clone(), 42).unwrap();
    assert_eq!(new.entries(), vec![(vec![1], vec![1])]);
    let crashed = Files::from_image(lost_relaxed.crash().resolve("-").unwrap());
    assert_eq!(Correct::open(crashed, 43).unwrap().entries(), new.entries());
}

#[test]
fn corruption_window_ends_at_any_surviving_post_flush_record() {
    use exact_store_faults::{Files, OpenError, Subject, UNIT};
    use exact_store_files::FileLayer;

    // Exercise damage in both records of a shared flush group and in an exactly full unit.
    for (shape, damage, expected_keys) in [
        (0, 2 * UNIT + 39, vec![1]),
        (0, 2 * UNIT + 79, vec![1, 2]),
        (1, 2 * UNIT + 39, vec![1]),
    ] {
        let mut files = Files::default();
        let mut writer = Correct::open(files.clone(), 1).unwrap();
        writer.commit(Strict, &put(1)).unwrap();
        if shape == 0 {
            writer.commit(Relaxed, &put(2)).unwrap();
            writer.commit(Strict, &put(3)).unwrap();
            assert_eq!(files.len(2), Ok((2 * UNIT + 80) as u64));
        } else {
            writer
                .commit(Strict, &[Edit::Put(vec![2], vec![2; UNIT - 39])])
                .unwrap();
            assert_eq!(files.len(2), Ok((3 * UNIT) as u64));
        }
        writer.commit(Relaxed, &put(4)).unwrap();
        let crash = files.crash().flipped(2, damage as u64, 0).unwrap();
        let before = Files::from_image(crash.resolve("-").unwrap());
        let opened = Correct::open(before.clone(), 2).unwrap();
        assert_eq!(
            opened
                .entries()
                .into_iter()
                .map(|(key, _)| key[0])
                .collect::<Vec<_>>(),
            expected_keys
        );
        let after = Files::from_image(crash.resolve("0:1").unwrap());
        let untouched = after.crash();
        assert!(matches!(
            Correct::open(after.clone(), 2),
            Err(OpenError::CannotRecover)
        ));
        assert_eq!(after.crash(), untouched);
    }
}

#[test]
fn early_ack_preserves_alignment_after_deferred_flush() {
    use exact_store_faults::{Files, Subject, UNIT};
    use exact_store_files::FileLayer;

    fn run<const DEFECT: u8>() -> exact_store_faults::Image {
        let mut files = Files::default();
        let mut log = Log::<DEFECT>::open(files.clone(), 1).unwrap();
        log.commit(Strict, &put(1)).unwrap();
        log.commit(Relaxed, &put(2)).unwrap();
        assert_eq!(files.len(2), Ok((2 * UNIT + 40) as u64));
        files.crash().resolve("0:1").unwrap()
    }

    assert_eq!(
        run::<{ Defect::None as u8 }>(),
        run::<{ Defect::EarlyAck as u8 }>()
    );
}

#[test]
fn seeded_append_after_torn_repair_touches_a_recovered_unit() {
    reject::<{ Defect::AppendAfterTornRepair as u8 }>(
        Rule::Strict,
        &[Step::Commit(Strict, put(1))],
    );
}
