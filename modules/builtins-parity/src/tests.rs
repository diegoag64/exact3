use super::*;

#[test]
fn open_url_wakelock_and_share_work_across_desktop_and_mobile_backends() {
    let mut schemes = BTreeSet::new();
    schemes.insert("https".into());
    schemes.insert("mailto".into());

    dispatch_open_url("https://example.com/docs", &schemes, |_| Ok(())).unwrap();

    let mut wl = WakeLockSession::new(WakeLockBackend::WindowsExecutionState);
    assert_eq!(wl.backend(), WakeLockBackend::WindowsExecutionState);
    let t1 = wl.acquire().unwrap();
    let t2 = wl.acquire().unwrap();
    assert!(wl.is_os_lock_active());
    assert!(wl.release(t1));
    assert!(wl.is_os_lock_active());
    wl.destroy();
    assert!(!wl.is_os_lock_active());
    assert!(!wl.release(t2));
    assert!(wl.acquire().is_none());

    let mut png = PNG_SIG.to_vec();
    png.extend_from_slice(&[0u8; 16]);
    validate_share_payload(&SharePayload {
        title: Some("Chart".into()),
        text: Some("Snapshot".into()),
        url: Some("https://example.com/chart".into()),
        png_bytes: Some(png),
    })
    .unwrap();
}

#[test]
fn seeded_refuses_ungranted_open_url_honest_android_no_handler_and_bad_share() {
    let mut schemes = BTreeSet::new();
    schemes.insert("https".into());

    assert_eq!(
        dispatch_open_url("javascript:alert(1)", &schemes, |_| Ok(())),
        Err(OpenUrlError::SchemeNotGranted("javascript".into()))
    );
    assert_eq!(
        dispatch_open_url("custom://foo", &schemes, |_| Ok(())),
        Err(OpenUrlError::SchemeNotGranted("custom".into()))
    );
    // Android ActivityNotFoundException maps to honest NoHandler, never "opened".
    assert_eq!(
        dispatch_open_url("https://example.com", &schemes, |_| Err(
            "ActivityNotFoundException".into()
        )),
        Err(OpenUrlError::NoHandler("ActivityNotFoundException".into()))
    );

    assert_eq!(
        validate_share_payload(&SharePayload {
            title: None,
            text: None,
            url: None,
            png_bytes: None,
        }),
        Err(ShareError::EmptyPayload)
    );
    assert_eq!(
        validate_share_payload(&SharePayload {
            title: None,
            text: None,
            url: None,
            png_bytes: Some(b"not-a-png".to_vec()),
        }),
        Err(ShareError::InvalidPngSignature)
    );
}
