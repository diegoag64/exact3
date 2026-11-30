use super::*;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;
use exact_module_schema::closure::{
    solve_closure, AppModulePlan, ArtifactKind, ArtifactPlan, EmbedMode, SymbolRef,
};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn requires_usage_description_in_closure_and_validates() {
    let s = schema();
    s.validate().unwrap();
    validate_usage_description("Used to measure campaign performance.").unwrap();

    let mut cfg = BTreeMap::new();
    cfg.insert(
        PACKAGE_ID.into(),
        BTreeMap::from([(
            "usageDescription".into(),
            "Used to measure campaign performance.".into(),
        )]),
    );
    let plan = AppModulePlan {
        app_id: "com.example.att".into(),
        target: Target::Ios,
        profile: DistributionProfile::AppStore,
        embed_mode: EmbedMode::Standalone,
        selected_providers: BTreeMap::new(),
        config_values: cfg,
        acknowledged_privileged: BTreeSet::new(),
        artifacts: vec![ArtifactPlan {
            kind: ArtifactKind::MainExecutable,
            id: "main".into(),
            reached_symbols: vec![SymbolRef::Operation {
                package_id: PACKAGE_ID.into(),
                name: "request".into(),
            }],
            link_ahead_slices: vec![],
            opted_in_activation_roots: vec![],
        }],
    };
    let closure = solve_closure(&[&s], &plan).unwrap();
    assert!(closure
        .contributions
        .iter()
        .any(|c| matches!(c, BundleContribution::InfoPlist { key, .. } if key == "NSUserTrackingUsageDescription")));
}

#[test]
fn seeded_empty_usage_description_refused_and_reducer_pure() {
    assert!(validate_usage_description("   ").is_err());
    let env = StepEnv {
        now_ms: 0,
        target: Target::Ios,
        provider: "default".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let sched: Vec<_> = vec![
        ReducerInput::Call {
            request_id: 1,
            operation: "status".into(),
            args: BTreeMap::new(),
        },
        ReducerInput::Call {
            request_id: 2,
            operation: "request".into(),
            args: BTreeMap::new(),
        },
    ]
    .into_iter()
    .map(|i| (env.clone(), i))
    .collect();
    verify_reducer_purity(&TrackingConsentReducer, &sched, 0).unwrap();
}
