use super::*;
use exact_module_schema::closure::{
    solve_closure, AppModulePlan, ArtifactKind, ArtifactPlan, EmbedMode, SymbolRef,
};
use std::collections::BTreeMap;

#[test]
fn apple_and_google_slices_are_closure_scoped_and_verify_nonces() {
    let s = schema();
    s.validate().unwrap();

    // App using only Apple slice links zero Google units and requires zero Google grants.
    let mut cfg = BTreeMap::new();
    cfg.insert("apple.clientId".into(), "com.example.signin".into());
    let plan = AppModulePlan {
        app_id: "app.example".into(),
        target: Target::Ios,
        profile: DistributionProfile::AppStore,
        embed_mode: EmbedMode::Standalone,
        selected_providers: BTreeMap::new(),
        config_values: [(PACKAGE_ID.into(), cfg)].into_iter().collect(),
        acknowledged_privileged: BTreeSet::new(),
        artifacts: vec![ArtifactPlan {
            kind: ArtifactKind::MainExecutable,
            id: "main".into(),
            reached_symbols: vec![SymbolRef::Operation {
                package_id: PACKAGE_ID.into(),
                name: "signInWithApple".into(),
            }],
            link_ahead_slices: vec![],
            opted_in_activation_roots: vec![],
        }],
    };
    let resolved = solve_closure(&[&s], &plan).unwrap();
    assert!(resolved
        .linked_slices
        .iter()
        .all(|ls| !ls.link_unit.contains("google")));
    assert!(resolved.grants.contains(&GrantSpec::Capability {
        name: "signin.apple".into()
    }));
    assert!(!resolved.grants.contains(&GrantSpec::Capability {
        name: "signin.google".into()
    }));

    // Nonce SHA-256 verification.
    let mut granted = BTreeSet::new();
    granted.insert("com.example.signin".to_string());
    let hashed = authorize_request(
        SignInProvider::Apple,
        Target::Ios,
        "com.example.signin",
        "fresh-random-nonce-0123456789",
        &granted,
    )
    .unwrap();
    let assertion = SignInAssertion {
        provider: SignInProvider::Apple,
        identity_token: "jwt".into(),
        authorization_code: Some("code".into()),
        user_id: "u-1".into(),
        hashed_nonce: hashed,
    };
    verify_assertion_nonce("fresh-random-nonce-0123456789", &assertion).unwrap();
}

#[test]
fn seeded_refuses_ungranted_client_id_wrong_target_and_tampered_nonce() {
    let granted = BTreeSet::new();
    assert!(matches!(
        authorize_request(
            SignInProvider::Google,
            Target::Android,
            "ungranted-client-id",
            "fresh-random-nonce-0123456789",
            &granted,
        ),
        Err(SignInError::ClientIdGrantDenied { .. })
    ));

    let mut apple_granted = BTreeSet::new();
    apple_granted.insert("com.example.signin".to_string());
    assert_eq!(
        authorize_request(
            SignInProvider::Apple,
            Target::Android,
            "com.example.signin",
            "fresh-random-nonce-0123456789",
            &apple_granted,
        ),
        Err(SignInError::UnsupportedOnTarget(Target::Android))
    );

    let assertion = SignInAssertion {
        provider: SignInProvider::Google,
        identity_token: "jwt".into(),
        authorization_code: None,
        user_id: "g-1".into(),
        hashed_nonce: "0".repeat(64),
    };
    assert_eq!(
        verify_assertion_nonce("fresh-random-nonce-0123456789", &assertion),
        Err(SignInError::NonceMismatch)
    );
}
