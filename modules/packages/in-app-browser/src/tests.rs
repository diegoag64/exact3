use super::*;

#[test]
fn warmup_prelaunch_present_recovery_and_dismissal_work() {
    schema().validate().unwrap();
    let mut browser = InAppBrowserSession::default();
    browser.warmup().unwrap();
    browser
        .may_launch_url("https://docs.example/guide")
        .unwrap();

    let opts = BrowserOptions {
        toolbar_color_hex: Some("#102030".into()),
        initial_activity_height_px: Some(640),
        prefers_ephemeral: false,
    };
    // Failed presentation recovers state cleanly so retry succeeds.
    assert!(matches!(
        browser.present("https://docs.example/guide", &opts, |_, _| Err(
            "no keyWindow".into()
        )),
        Err(InAppBrowserError::PresentationFailed(_))
    ));
    assert!(!browser.is_presented());

    browser
        .present("https://docs.example/guide", &opts, |_, _| Ok(()))
        .unwrap();
    assert!(browser.is_presented());
    browser.on_dismissed();
    assert!(!browser.is_presented());
    assert_eq!(browser.dismissed_count(), 1);
    browser.destroy();
}

#[test]
fn seeded_refuses_non_http_urls_invalid_height_and_bad_color() {
    let mut browser = InAppBrowserSession::default();
    assert!(matches!(
        browser.may_launch_url("javascript:alert(1)"),
        Err(InAppBrowserError::UnsafeUrl(_))
    ));
    assert!(matches!(
        validate_options(&BrowserOptions {
            toolbar_color_hex: Some("red".into()),
            initial_activity_height_px: None,
            prefers_ephemeral: false,
        }),
        Err(InAppBrowserError::InvalidToolbarColor(_))
    ));
    assert!(matches!(
        validate_options(&BrowserOptions {
            toolbar_color_hex: None,
            initial_activity_height_px: Some(50),
            prefers_ephemeral: false,
        }),
        Err(InAppBrowserError::InvalidActivityHeight(50))
    ));
}
