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
fn seeded_skip_hole_checks_both_links() {
    use exact_store_faults::{Files, Subject, UNIT};
    use exact_store_files::FileLayer;

    type Skips = Log<{ Defect::SkipHole as u8 }>;
    for (change, crossed) in [(None, true), (Some(8), false), (Some(24), false)] {
        let mut files = Files::default();
        let mut writer = Correct::open(files.clone(), 1).unwrap();
        writer.commit(Relaxed, &put(1)).unwrap();
        let prefix = writer.entries();
        writer.commit(Relaxed, &put(2)).unwrap();
        let mut successor = [0; 40];
        files.read(2, (UNIT + 40) as u64, &mut successor).unwrap();
        if let Some(at) = change {
            successor[at] ^= 1;
            let checksum = log::crc(&successor[..36]);
            successor[36..].copy_from_slice(&checksum.to_le_bytes());
        }
        files.truncate(2, (UNIT + 40) as u64).unwrap();
        files.write(2, (3 * UNIT) as u64, &successor).unwrap();
        files.flush(2).unwrap();
        let image = files.crash().resolve("-").unwrap();
        assert_eq!(
            Correct::open(Files::from_image(image.clone()), 2)
                .unwrap()
                .entries(),
            prefix
        );
        let actual = Skips::open(Files::from_image(image), 2).unwrap().entries();
        assert_eq!(
            actual,
            if crossed { writer.entries() } else { prefix },
            "changed byte {change:?}"
        );
    }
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
    use exact_store_faults::generated;
    use std::time::Instant;

    let start = Instant::now();
    let mut total = [[(0, 0); 2]; 2];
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
        for (counts, coverage) in total.iter_mut().zip([report.script, report.recovery]) {
            for (count, (points, images)) in counts
                .iter_mut()
                .zip([coverage.exhaustive, coverage.sampled])
            {
                count.0 += points;
                count.1 += images;
            }
        }
    }
    println!(
        "passing log over {seeds} generated seeds and two authored scripts: script exhaustive {:?}, sampled {:?}; recovery exhaustive {:?}, sampled {:?}; {:?} wall (points, images)",
        total[0][0], total[0][1], total[1][0], total[1][1], start.elapsed()
    );
    assert!(total[0][0].0 >= 12 && total[0][1].0 > 0, "{total:?}");
    assert!(total[1][0].0 > 0, "{total:?}");
    if limits.exhaustive == 16 {
        assert!(total[1][1].0 > 0, "{total:?}");
    }
}

#[test]
fn formatted_log_survives() {
    measure(
        1,
        Limits {
            exhaustive: 16,
            samples: 4,
        },
    );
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

    for (epoch, key) in [(2, 2), (42, 7), (101, 11)] {
        let script = [
            Step::Commit(Strict, put(1)),
            Step::Commit(Relaxed, put(key)),
            Step::Takeover(epoch),
        ];
        reject::<{ Defect::ForgetOnTakeover as u8 }>(Rule::WholePrefix, &script);
    }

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
fn seeded_corruption_uses_a_surviving_boundary_record() {
    use exact_store_faults::{Files, Subject, UNIT};

    for (whole_unit, damaged, offset) in [(false, 2, 39), (false, 3, 79), (true, 2, 39)] {
        let mut script = vec![Step::Commit(Strict, put(1))];
        if whole_unit {
            script.push(Step::Commit(
                Strict,
                vec![Edit::Put(vec![2], vec![2; UNIT - 39])],
            ));
        } else {
            script.extend([Step::Commit(Relaxed, put(2)), Step::Commit(Strict, put(3))]);
        }
        script.extend([Step::Commit(Relaxed, put(4)), Step::Commit(Relaxed, put(5))]);
        let offset = (2 * UNIT + offset) as u64;
        if damaged == 2 && !whole_unit {
            for (must_refuse, choices) in [(true, "-"), (false, "0:1")] {
                script.push(Step::Corrupt {
                    commit: damaged,
                    file: 2,
                    offset,
                    bit: 0,
                    must_refuse,
                });
                let finding = explore::<Correct>(17, &script, LIMITS)
                    .expect_err("a fixed verdict cannot judge all images");
                println!("{finding}");
                assert_eq!(finding.rule, Rule::Refusal);
                assert!(finding.line.contains(&format!("choices={choices} ")));
                script.pop();
            }
        }
        let files = Files::default();
        let mut writer = Correct::open(files.clone(), 1).unwrap();
        for step in &script {
            let Step::Commit(durability, edits) = step else {
                unreachable!()
            };
            writer.commit(*durability, edits).unwrap();
        }
        let crash = files.crash().flipped(2, offset, 0).unwrap();
        let later_only = crash.resolve("1:1").unwrap();
        assert!(crash
            .states(17, LIMITS.exhaustive, LIMITS.samples)
            .images
            .contains_key(&later_only));
        assert_eq!(&later_only[&2][3 * UNIT..3 * UNIT + 40], &[0; 40]);
        assert!(later_only[&2][3 * UNIT + 40..]
            .iter()
            .any(|&byte| byte != 0));
        let later_only = Correct::open(Files::from_image(later_only), 2).unwrap();
        let expected = if damaged == 2 {
            vec![(vec![1], vec![1])]
        } else {
            vec![(vec![1], vec![1]), (vec![2], vec![2])]
        };
        assert_eq!(later_only.entries(), expected);

        script.push(Step::CorruptAfterFlush {
            commit: damaged,
            file: 2,
            offset,
            bit: 0,
            witness: 3 * UNIT..3 * UNIT + 40,
        });
        if damaged == 2 && !whole_unit {
            reject::<{ Defect::StopAtBad as u8 }>(Rule::Refusal, &script);
        } else {
            explore::<Correct>(17, &script, LIMITS).unwrap();
        }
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

#[test]
fn seeded_shared_unit_in_sampled_search() {
    let mut script = vec![Step::Commit(Strict, put(1))];
    script.extend((2..=7).map(|key| Step::Commit(Relaxed, put(key))));
    let limits = Limits {
        exhaustive: 0,
        samples: 0,
    };
    explore::<Correct>(17, &script, limits).unwrap();
    let finding = explore::<Log<{ Defect::SharedUnit as u8 }>>(17, &script, limits)
        .expect_err("fixed histories accepted an append in the flushed unit");
    println!("{finding}");
    assert_eq!(finding.rule, Rule::Strict);
    assert!(finding.line.contains("choices=0:2 "));
    assert!(replay::<Log<{ Defect::SharedUnit as u8 }>>(&script, &finding.line).is_some());
}

#[test]
fn seeded_generated_header_straddles_a_unit() {
    let script = exact_store_faults::generated(1, 2);
    reject::<{ Defect::SplitHeader as u8 }>(Rule::Strict, &script);
}

#[test]
fn generated_records_reach_sector_and_unit_edges() {
    use exact_store_faults::{generated, Files, Subject, UNIT};
    use exact_store_files::FileLayer;

    for (seed, end) in [510, UNIT - 2, 514, UNIT + 10, UNIT, 3 * UNIT + 24]
        .into_iter()
        .enumerate()
    {
        let mut files = Files::default();
        let script = generated(seed as u64, 2);
        let mut writer = Correct::open(files.clone(), 1).unwrap();
        for (index, step) in script.into_iter().enumerate() {
            let Step::Commit(durability, edits) = step else {
                panic!("expected a commit")
            };
            writer.commit(durability, &edits).unwrap();
            let extra = if index == 0 {
                0
            } else if seed == 1 {
                48
            } else {
                40
            };
            assert_eq!(files.len(2), Ok((UNIT + end + extra) as u64));
        }
        let image = files.crash().resolve("-").unwrap();
        let reopened = Correct::open(Files::from_image(image), 2).unwrap();
        assert_eq!(reopened.entries(), writer.entries());
        assert_eq!(reopened.entries().len(), 2);
    }
}

#[test]
fn seeded_first_open_leaves_a_short_unit() {
    reject::<{ Defect::ShortFirstUnit as u8 }>(Rule::Strict, &[]);
}

#[test]
fn damaged_first_unit_with_a_record_is_untouched() {
    use exact_store_faults::{Files, OpenError, Subject};

    let files = Files::default();
    Correct::open(files.clone(), 1)
        .unwrap()
        .commit(Strict, &put(1))
        .unwrap();
    let image = files
        .crash()
        .flipped(2, 0, 0)
        .unwrap()
        .resolve("-")
        .unwrap();
    let files = Files::from_image(image);
    let before = files.crash();
    assert!(matches!(
        Correct::open(files.clone(), 2),
        Err(OpenError::CannotRecover)
    ));
    assert_eq!(files.crash(), before);
}

#[test]
fn seeded_append_after_refused_repair() {
    reject::<{ Defect::AppendAfterRefusal as u8 }>(
        Rule::Refusal,
        &[
            Step::Commit(Strict, put(1)),
            Step::Commit(Relaxed, vec![Edit::Put(vec![2], vec![2; 512])]),
        ],
    );
}

#[test]
fn seeded_reopen_understates_flushed_through() {
    use exact_store_faults::{Files, Subject};

    type Understates = Log<{ Defect::UnderstatedFlush as u8 }>;
    let files = Files::default();
    Correct::open(files.clone(), 1)
        .unwrap()
        .commit(Strict, &put(1))
        .unwrap();
    let mut writer = Understates::open(files.clone(), 2).unwrap();
    writer.commit(Relaxed, &put(2)).unwrap();
    writer.commit(Strict, &put(3)).unwrap();
    let image = files.crash().resolve("-").unwrap();
    assert_eq!(
        Correct::open(Files::from_image(image), 3)
            .unwrap()
            .entries(),
        vec![(vec![1], vec![1])]
    );

    let script = [
        Step::Commit(Strict, put(1)),
        Step::Takeover(2),
        Step::Commit(Relaxed, put(2)),
        Step::Commit(Strict, put(3)),
    ];
    reject::<{ Defect::UnderstatedFlush as u8 }>(Rule::Strict, &script);
}

#[test]
fn seeded_coverage_counts_script_points_without_recovery() {
    let script = [Step::Commit(Strict, put(1))];
    let starting = explore::<Correct>(17, &[], LIMITS).unwrap();
    let report = explore::<Correct>(17, &script, LIMITS).unwrap();
    assert_eq!(starting.script.exhaustive, (12, 40));
    assert_eq!(report.script.exhaustive, (16, 48));
    assert_eq!(report.script.sampled, (0, 0));
    assert!(report.recovery.exhaustive.0 > report.script.exhaustive.0);
    let collapsed = explore::<Correct>(
        17,
        &script,
        Limits {
            exhaustive: 0,
            samples: 0,
        },
    )
    .unwrap();
    assert_eq!(collapsed.script.exhaustive, (0, 0));
    assert_eq!(collapsed.script.sampled.0, 16);
}

#[test]
fn seeded_write_reports_success_after_short_store() {
    reject::<{ Defect::ShortWriteReportedAsSuccess as u8 }>(
        Rule::Strict,
        &[Step::Commit(Strict, put(1))],
    );
}
