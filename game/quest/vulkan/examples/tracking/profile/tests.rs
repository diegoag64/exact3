use super::*;

#[test]
fn a_request_or_a_half_rate_app_does_not_prove_ninety_hertz() {
    assert!(at_target(Some(89.99), SECOND / 90));
    assert!(!at_target(None, SECOND / 90));
    assert!(!at_target(Some(72.), SECOND / 90));
    assert!(!at_target(Some(90.), SECOND / 45));
    assert!(Profile::default().report().is_err());
}

#[test]
fn only_both_eyes_with_both_passes_count() {
    let mut profile = Profile::default();
    profile.include([SubmissionId(11), SubmissionId(12)]);
    profile.include([SubmissionId(15), SubmissionId(16)]);
    for id in (9..=16).rev() {
        for pass in [PRESENT, ((id - 1) % 2) as u32] {
            let nanos = (id != 16 || pass != PRESENT).then_some(id + u64::from(pass));
            profile.record(&Reply {
                submission: SubmissionId(id),
                generation: 0,
                body: ReplyBody::PassTime { pass, nanos },
            });
        }
    }
    assert_eq!(profile.timings(), (vec![11, 13], vec![13, 14]));
}

#[test]
fn reports_nearest_rank_and_includes_the_worst_sample() {
    assert_eq!(distribution(vec![]), None);
    assert_eq!(
        distribution((1..=100).rev().map(|x| x * 1_000_000).collect()),
        Some([95., 99., 100.])
    );
}

#[test]
fn coverage_requires_fifteen_seconds_worth_of_complete_pairs() {
    for pairs in [1349, 1350] {
        let profile = Profile {
            eyes: vec![Some([Some(1), Some(2)]); 2 * pairs],
            periods: vec![11_111_111; pairs],
            ..Profile::default()
        };
        assert_eq!(profile.report().is_ok(), pairs == 1350);
    }
}

#[test]
fn shared_submissions_count_once_including_odd_offsets() {
    let mut profile = Profile::default();
    for id in [4, 5, 7] {
        profile.include([SubmissionId(id); 2]);
    }
    for id in [7, 6, 5, 4] {
        for pass in [PRESENT, 0] {
            profile.record(&Reply {
                submission: SubmissionId(id),
                generation: 0,
                body: ReplyBody::PassTime {
                    pass,
                    nanos: (id != 7 || pass != 0).then_some(100 * id + u64::from(pass)),
                },
            });
        }
    }
    assert_eq!(profile.timings(), (vec![400, 500], vec![402, 502]));
}

#[test]
fn direct_pairs_need_scene_times_and_no_final_draw() {
    for shared in [true, false] {
        let mut profile = Profile::new(Some(SampleCount::Four));
        let ids = [SubmissionId(5), SubmissionId(if shared { 5 } else { 6 })];
        profile.include(ids);
        if !shared {
            profile.record(&Reply {
                submission: ids[1],
                generation: 0,
                body: ReplyBody::PassTime {
                    pass: 1,
                    nanos: Some(10),
                },
            });
        }
        assert!(profile.timings().0.is_empty());
        profile.record(&Reply {
            submission: ids[0],
            generation: 0,
            body: ReplyBody::PassTime {
                pass: 0,
                nanos: Some(10),
            },
        });
        assert_eq!(
            profile.timings(),
            (vec![10; if shared { 1 } else { 2 }], vec![])
        );
        profile.record(&Reply {
            submission: ids[0],
            generation: 0,
            body: ReplyBody::PassTime {
                pass: PRESENT,
                nanos: Some(1),
            },
        });
        assert!(profile.timings().0.is_empty());
        assert!(profile
            .report()
            .unwrap_err()
            .to_string()
            .contains("unexpected"));
    }
}
