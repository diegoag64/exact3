use super::*;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn buckets_ages_across_three_sorted_thresholds() {
    let gates = [13, 16, 18];
    assert_eq!(
        bucket_age(11, &gates).unwrap(),
        AgeRangeSignal {
            lower_bound: None,
            upper_bound: Some(12),
            verified: true,
        }
    );
    assert_eq!(
        bucket_age(16, &gates).unwrap(),
        AgeRangeSignal {
            lower_bound: Some(16),
            upper_bound: Some(17),
            verified: true,
        }
    );
    assert_eq!(
        bucket_age(25, &gates).unwrap(),
        AgeRangeSignal {
            lower_bound: Some(18),
            upper_bound: None,
            verified: true,
        }
    );
}

#[test]
fn seeded_unsorted_thresholds_refused_and_reducer_pure() {
    schema().validate().unwrap();
    assert_eq!(
        validate_thresholds(&[18, 13]),
        Err(AgeRangeError::InvalidThresholdOrder)
    );
    assert_eq!(
        validate_thresholds(&[10, 13, 16, 18]),
        Err(AgeRangeError::TooManyThresholds(4))
    );

    let env = StepEnv {
        now_ms: 0,
        target: Target::Ios,
        provider: "default".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let sched: Vec<_> = vec![ReducerInput::Call {
        request_id: 1,
        operation: "requestAgeRange".into(),
        args: BTreeMap::new(),
    }]
    .into_iter()
    .map(|i| (env.clone(), i))
    .collect();
    verify_reducer_purity(&AgeRangeReducer, &sched, 0).unwrap();
}
