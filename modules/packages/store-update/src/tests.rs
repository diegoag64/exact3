use super::*;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn parses_app_transaction_environment_and_play_priority() {
    assert_eq!(
        parse_app_transaction_environment("Production").unwrap(),
        StoreEnvironment::Production
    );
    assert_eq!(
        parse_app_transaction_environment("sandbox").unwrap(),
        StoreEnvironment::Sandbox
    );
    assert_eq!(recommended_play_mode(2, 3), PlayUpdateMode::Flexible);
    assert_eq!(recommended_play_mode(4, 1), PlayUpdateMode::Immediate);
    assert_eq!(recommended_play_mode(1, 20), PlayUpdateMode::Immediate);
}

#[test]
fn seeded_invalid_environment_refused_and_reducer_pure() {
    schema().validate().unwrap();
    assert!(parse_app_transaction_environment("embedded-provision").is_err());

    let env = StepEnv {
        now_ms: 0,
        target: Target::Ios,
        provider: "default".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let sched: Vec<_> = vec![ReducerInput::Call {
        request_id: 1,
        operation: "environment".into(),
        args: BTreeMap::new(),
    }]
    .into_iter()
    .map(|i| (env.clone(), i))
    .collect();
    verify_reducer_purity(&StoreUpdateReducer, &sched, 0).unwrap();
}
