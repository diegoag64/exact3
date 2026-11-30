use super::*;
use exact_module_schema::closure::{
    solve_closure, AppModulePlan, ArtifactKind, ArtifactPlan, EmbedMode, SymbolRef,
};
use serde_json::json;
use std::collections::BTreeSet;

#[test]
fn tier2_convex_isolation_adds_zero_grants_or_contributions_and_syncs_queries() {
    let s = schema();
    s.validate().unwrap();

    // Unused: links zero slices.
    let unused_plan = AppModulePlan {
        app_id: "app.plain".into(),
        target: Target::Ios,
        profile: DistributionProfile::AppStore,
        embed_mode: EmbedMode::Standalone,
        selected_providers: BTreeMap::new(),
        config_values: BTreeMap::new(),
        acknowledged_privileged: BTreeSet::new(),
        artifacts: vec![ArtifactPlan {
            kind: ArtifactKind::MainExecutable,
            id: "main".into(),
            reached_symbols: vec![],
            link_ahead_slices: vec![],
            opted_in_activation_roots: vec![],
        }],
    };
    let unused = solve_closure(&[&s], &unused_plan).unwrap();
    assert!(unused.linked_slices.is_empty());

    // Used: zero native permissions, zero bundle contributions, zero host services (`tier2-isolation`).
    let used_plan = AppModulePlan {
        artifacts: vec![ArtifactPlan {
            kind: ArtifactKind::MainExecutable,
            id: "main".into(),
            reached_symbols: vec![SymbolRef::Operation {
                package_id: PACKAGE_ID.into(),
                name: "syncStatus".into(),
            }],
            link_ahead_slices: vec![],
            opted_in_activation_roots: vec![],
        }],
        ..unused_plan
    };
    let used = solve_closure(&[&s], &used_plan).unwrap();
    assert!(used.grants.is_empty());
    assert!(used.contributions.is_empty());
    assert!(used
        .linked_slices
        .iter()
        .all(|ls| ls.host_services.is_empty()));

    let mut client = ConvexSyncClient::new("https://happy-otter-123.convex.cloud").unwrap();
    let (qid, msg) = client
        .subscribe("tasks:list", json!({"limit": 20}))
        .unwrap();
    assert!(matches!(
        msg,
        SyncMessage::ModifyQuerySet { new_version: 1, .. }
    ));
    client.apply_transition(vec![(qid, json!([{"id": 1}]))]);
    assert_eq!(client.query_value(qid), Some(&json!([{"id": 1}])));
    let mut_msg = client
        .enqueue_mutation("tasks:create", json!({"title": "Ship"}))
        .unwrap();
    assert!(matches!(
        mut_msg,
        SyncMessage::Mutation { request_id: 1, .. }
    ));
}

#[test]
fn seeded_refuses_insecure_deployment_url_and_malformed_udf_path() {
    assert!(matches!(
        ConvexSyncClient::new("http://insecure.example"),
        Err(ConvexError::InvalidDeploymentUrl(_))
    ));
    let mut client = ConvexSyncClient::new("https://demo.convex.cloud").unwrap();
    assert_eq!(
        client.subscribe("missing_colon", json!({})),
        Err(ConvexError::EmptyUdfPath)
    );
}
