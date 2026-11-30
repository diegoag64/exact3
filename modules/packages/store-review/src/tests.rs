use super::*;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn enforces_cooldown_and_annual_quota() {
    let day = 24 * 60 * 60 * 1_000u64;
    assert_eq!(
        evaluate_prompt_eligibility(&[], 10 * day),
        ReviewPromptDecision::Show
    );
    assert_eq!(
        evaluate_prompt_eligibility(&[10 * day], 15 * day),
        ReviewPromptDecision::ThrottledCooldown
    );
    assert_eq!(
        evaluate_prompt_eligibility(&[10 * day, 40 * day, 90 * day], 150 * day),
        ReviewPromptDecision::ThrottledAnnualQuota
    );
}

#[test]
fn seeded_schema_valid_and_reducer_pure() {
    schema().validate().unwrap();
    let env = StepEnv {
        now_ms: 100_000,
        target: Target::Ios,
        provider: "default".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let sched: Vec<_> = vec![ReducerInput::Call {
        request_id: 1,
        operation: "requestReview".into(),
        args: BTreeMap::new(),
    }]
    .into_iter()
    .map(|i| (env.clone(), i))
    .collect();
    verify_reducer_purity(&StoreReviewReducer, &sched, 0).unwrap();
}
