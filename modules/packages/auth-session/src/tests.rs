use super::*;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::thread;

fn user_ctx() -> CallContext {
    CallContext {
        session_id: 1,
        generation: 1,
        owner: 1,
        request_id: 1,
        origin: CallOrigin::UserGesture,
        user_activation: true,
        foreground: true,
        parent_lease: None,
        presentation_id: None,
    }
}

#[test]
fn loopback_auth_session_delivers_verified_callback_and_destroys_cleanly() {
    schema().validate().unwrap();
    let mut core = AuthSessionCore::default();
    let mut grants = BTreeSet::new();
    grants.insert("http://127.0.0.1/auth/cb".to_string());

    let (cb_url, addr) = core
        .begin(
            1,
            AuthSessionRequest {
                auth_url: "https://idp.example/authorize".into(),
                callback_url: String::new(),
                state: "csrf-token-42".into(),
                ephemeral: true,
            },
            &grants,
            &user_ctx(),
            Some("/auth/cb"),
        )
        .unwrap();
    assert_eq!(core.is_ephemeral_active(), Some(true));
    let addr = addr.unwrap();
    assert!(cb_url.starts_with(&format!("http://127.0.0.1:{}/auth/cb", addr.port())));

    let client = thread::spawn(move || {
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(b"GET /auth/cb?code=auth-code-9&state=csrf-token-42 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        let mut resp = String::new();
        let _ = s.read_to_string(&mut resp);
        resp
    });

    let res = core.accept_loopback_callback().unwrap();
    let resp = client.join().unwrap();
    assert!(resp.contains("200 OK"));
    assert_eq!(res.code.as_deref(), Some("auth-code-9"));
    assert_eq!(res.state, "csrf-token-42");

    core.destroy();
    assert_eq!(
        core.begin(
            2,
            AuthSessionRequest {
                auth_url: "https://idp.example/authorize".into(),
                callback_url: "http://127.0.0.1/auth/cb".into(),
                state: "s2".into(),
                ephemeral: false,
            },
            &grants,
            &user_ctx(),
            None,
        ),
        Err(AuthSessionError::Destroyed)
    );
}

#[test]
fn seeded_refuses_ungranted_callback_csrf_mismatch_and_concurrent_session() {
    let mut core = AuthSessionCore::default();
    let mut grants = BTreeSet::new();
    grants.insert("myapp://auth/callback".to_string());

    // Ungranted callback refused.
    assert!(matches!(
        core.begin(
            1,
            AuthSessionRequest {
                auth_url: "https://idp.example/authorize".into(),
                callback_url: "evil://steal".into(),
                state: "state-1".into(),
                ephemeral: false,
            },
            &grants,
            &user_ctx(),
            None,
        ),
        Err(AuthSessionError::GrantDenied(_))
    ));

    // Start valid session; second concurrent session fails Busy.
    core.begin(
        1,
        AuthSessionRequest {
            auth_url: "https://idp.example/authorize".into(),
            callback_url: "myapp://auth/callback".into(),
            state: "state-1".into(),
            ephemeral: false,
        },
        &grants,
        &user_ctx(),
        None,
    )
    .unwrap();
    assert_eq!(
        core.begin(
            2,
            AuthSessionRequest {
                auth_url: "https://idp.example/authorize".into(),
                callback_url: "myapp://auth/callback".into(),
                state: "state-2".into(),
                ephemeral: false,
            },
            &grants,
            &user_ctx(),
            None,
        ),
        Err(AuthSessionError::Busy)
    );

    // CSRF state mismatch refused.
    assert!(matches!(
        core.complete_redirect(1, "myapp://auth/callback?code=c&state=wrong-state"),
        Err(AuthSessionError::StateMismatch { .. })
    ));
}
