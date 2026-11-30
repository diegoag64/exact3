use super::*;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn validates_rfc6763_service_types_and_streams_discoveries() {
    assert_eq!(validate_service_type("_HTTP._tcp.").unwrap(), "_http._tcp");
    assert_eq!(
        enforce_dns_sd_grant("_ipp._tcp", "_ipp._tcp").unwrap(),
        "_ipp._tcp"
    );

    let mut session = DiscoverySession::new(8);
    session
        .record(DiscoveredService {
            instance_name: "Printer A".into(),
            service_type: "_ipp._tcp".into(),
            port: 631,
            txt: vec![("rp".into(), "ipp/print".into())],
        })
        .unwrap();
    assert_eq!(session.drain(8).len(), 1);
    session.destroy();
}

#[test]
fn seeded_grant_mismatch_and_bad_type_refused() {
    schema().validate().unwrap();
    assert!(validate_service_type("http._tcp").is_err());
    assert!(matches!(
        enforce_dns_sd_grant("_ssh._tcp", "_http._tcp"),
        Err(DnsSdError::GrantScopeMismatch { .. })
    ));

    let env = StepEnv {
        now_ms: 0,
        target: Target::Linux,
        provider: "default".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let mut args = BTreeMap::new();
    args.insert("serviceType".into(), json!("_http._tcp"));
    let sched: Vec<_> = vec![ReducerInput::Call {
        request_id: 1,
        operation: "startBrowse".into(),
        args,
    }]
    .into_iter()
    .map(|i| (env.clone(), i))
    .collect();
    verify_reducer_purity(&LocalNetworkReducer, &sched, 0).unwrap();
}
