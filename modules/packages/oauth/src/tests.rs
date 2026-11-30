use super::*;
use exact_module_schema::codegen::generate_typescript_dts;

fn sample_config() -> ProviderConfig {
    ProviderConfig {
        issuer: "https://idp.example".into(),
        authorization_endpoint: "https://idp.example/authorize".into(),
        token_endpoint: "https://idp.example/token".into(),
        revocation_endpoint: Some("https://idp.example/revoke".into()),
        end_session_endpoint: Some("https://idp.example/logout".into()),
        client_id: "client-123".into(),
        redirect_uri: "myapp://cb".into(),
        require_rfc9207_iss: true,
        allow_lan_dev_http: false,
    }
}

fn make_jwt(claims: &Json) -> String {
    let hdr = base64url_encode(br#"{"alg":"RS256","typ":"JWT"}"#);
    let body = base64url_encode(claims.to_string().as_bytes());
    format!("{hdr}.{body}.sig")
}

#[test]
fn pkce_rfc7636_vector_oauth_flow_refresh_and_ts_codegen() {
    let s = schema();
    s.validate().unwrap();
    let ts = generate_typescript_dts(&s);
    assert!(ts.content.contains("signIn"));
    assert!(ts.content.contains("refresh"));

    // RFC 7636 Appendix B official S256 test vector.
    let challenge = pkce_s256_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk").unwrap();
    assert_eq!(challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");

    let mut origins = BTreeSet::new();
    origins.insert(Origin::new("https", "idp.example", 443));

    // Two independent instances share zero global state.
    let mut client_a = OAuthClient::new(sample_config());
    let mut client_b = OAuthClient::new(sample_config());

    let mut extra = BTreeMap::new();
    extra.insert("prompt".into(), "consent".into());
    let pending = client_a
        .begin_authorize(
            "state-a",
            "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk",
            Some("nonce-a"),
            &extra,
            &origins,
        )
        .unwrap();
    assert!(pending.authorize_url.contains("prompt=consent"));
    assert!(pending.authorize_url.contains("code_challenge_method=S256"));

    // client_b does not see client_a's pending state.
    let mut cb = BTreeMap::new();
    cb.insert("state".into(), "state-a".into());
    cb.insert("code".into(), "code-1".into());
    cb.insert("iss".into(), "https://idp.example".into());
    assert_eq!(
        client_b.verify_callback(&cb),
        Err(OAuthError::StateMismatch)
    );

    let (code, consumed) = client_a.verify_callback(&cb).unwrap();
    assert_eq!(code, "code-1");
    assert_eq!(consumed.nonce.as_deref(), Some("nonce-a"));

    let id_token = make_jwt(&json!({
        "iss": "https://idp.example",
        "aud": "client-123",
        "nonce": "nonce-a",
        "exp": 1_800_000_000i64,
    }));
    let stored = client_a
        .store_tokens(
            TokenSet {
                access_token: "acc-1".into(),
                refresh_token: Some("ref-1".into()),
                id_token: Some(id_token),
                expires_at_secs: 1_800_000_000,
                rotation_epoch: 0,
            },
            Some("nonce-a"),
            1_799_999_000,
        )
        .unwrap();
    assert_eq!(stored.rotation_epoch, 1);

    let (tok_ep, rt) = client_a.prepare_refresh(&origins).unwrap();
    assert_eq!(tok_ep, "https://idp.example/token");
    assert_eq!(rt, "ref-1");

    // Logout URL only emitted AFTER revocation finishes.
    client_a.complete_revocation(true).unwrap();
    let logout = client_a
        .build_logout_url("myapp://logged-out")
        .unwrap()
        .unwrap();
    assert!(logout.contains("https://idp.example/logout"));
}

#[test]
fn seeded_refuses_rfc9207_mismatch_expired_token_without_date_and_premature_logout() {
    let mut origins = BTreeSet::new();
    origins.insert(Origin::new("https", "idp.example", 443));
    let mut client = OAuthClient::new(sample_config());

    client
        .begin_authorize(
            "st-99",
            "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk",
            Some("n-99"),
            &BTreeMap::new(),
            &origins,
        )
        .unwrap();

    // Missing or wrong RFC 9207 `iss` refused.
    let mut bad_iss = BTreeMap::new();
    bad_iss.insert("state".into(), "st-99".into());
    bad_iss.insert("code".into(), "c".into());
    bad_iss.insert("iss".into(), "https://attacker.example".into());
    assert!(matches!(
        client.verify_callback(&bad_iss),
        Err(OAuthError::IssuerMismatch { .. })
    ));

    // Expired ID token refused using explicit clock (never skipped when HTTP Date is absent).
    let expired = make_jwt(&json!({
        "iss": "https://idp.example",
        "aud": "client-123",
        "nonce": "n-99",
        "exp": 1_700_000_000i64,
    }));
    assert!(matches!(
        client.store_tokens(
            TokenSet {
                access_token: "a".into(),
                refresh_token: Some("r".into()),
                id_token: Some(expired),
                expires_at_secs: 1_700_000_000,
                rotation_epoch: 0,
            },
            Some("n-99"),
            1_700_001_000,
        ),
        Err(OAuthError::TokenExpired { .. })
    ));

    // Logout popup before revocation refused.
    assert_eq!(
        client.build_logout_url("myapp://done"),
        Err(OAuthError::RevocationRequiredBeforeLogout)
    );
}
