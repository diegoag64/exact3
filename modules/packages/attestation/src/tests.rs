use super::*;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn validates_ios_and_android_attestation_requests() {
    let ios_req = AttestationRequest {
        nonce: vec![0xAB; 32],
        cloud_project_number: None,
    };
    validate_request(&ios_req, Target::Ios).unwrap();
    assert_eq!(
        validate_request(&ios_req, Target::Android),
        Err(AttestationError::MissingCloudProjectNumber)
    );

    let android_req = AttestationRequest {
        nonce: vec![0xCD; 32],
        cloud_project_number: Some(123_456_789),
    };
    validate_request(&android_req, Target::Android).unwrap();
}

#[test]
fn seeded_short_nonce_rejected_and_reducer_pure() {
    schema().validate().unwrap();
    assert!(matches!(
        validate_request(
            &AttestationRequest {
                nonce: vec![1, 2, 3],
                cloud_project_number: Some(1),
            },
            Target::Ios,
        ),
        Err(AttestationError::NonceTooShort(3))
    ));

    let env = StepEnv {
        now_ms: 0,
        target: Target::Ios,
        provider: "default".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let sched: Vec<_> = vec![ReducerInput::Call {
        request_id: 1,
        operation: "generateKey".into(),
        args: BTreeMap::new(),
    }]
    .into_iter()
    .map(|i| (env.clone(), i))
    .collect();
    verify_reducer_purity(&AttestationReducer, &sched, 0).unwrap();
}
