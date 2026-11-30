use super::*;

#[test]
fn app_scoped_windows_are_isolated_and_bounds_constraints_clamp() {
    schema().validate().unwrap();
    let mut mgr = DesktopWindowManager::default();
    let w_a = mgr.open_window(
        "app.alpha",
        WindowKind::Standard,
        Rect {
            x: 10,
            y: 20,
            width: 800,
            height: 600,
        },
    );
    let w_b = mgr.open_window(
        "app.beta",
        WindowKind::Panel,
        Rect {
            x: 100,
            y: 100,
            width: 400,
            height: 300,
        },
    );

    assert_eq!(mgr.list_own_windows("app.alpha").len(), 1);
    assert_eq!(mgr.list_own_windows("app.alpha")[0].handle, w_a);
    assert_eq!(mgr.list_own_windows("app.beta").len(), 1);
    assert_eq!(mgr.list_own_windows("app.beta")[0].handle, w_b);

    let clamped = mgr
        .set_bounds(
            "app.alpha",
            w_a,
            Rect {
                x: 0,
                y: 0,
                width: 20,
                height: 10,
            },
        )
        .unwrap();
    assert_eq!(clamped.width, 100);
    assert_eq!(clamped.height, 80);

    let mut sys_grants = SessionGrants::default();
    sys_grants.capabilities.insert(GRANT_SYSTEM_QUERY.into());
    assert_eq!(
        mgr.get_window_at_point(SessionRole::StandaloneHost, &sys_grants, 150, 150),
        Ok(Some(w_b))
    );
    assert_eq!(
        mgr.get_frontmost_window(SessionRole::StandaloneHost, &sys_grants),
        Ok(Some(w_b))
    );

    // Destroying app.alpha removes ONLY app.alpha's windows.
    mgr.destroy_app_windows("app.alpha");
    assert!(mgr.list_own_windows("app.alpha").is_empty());
    assert_eq!(mgr.list_own_windows("app.beta").len(), 1);
}

#[test]
fn seeded_refuses_cross_app_mutation_missing_system_grant_and_embedded_guest() {
    let mut mgr = DesktopWindowManager::default();
    let w_a = mgr.open_window(
        "app.alpha",
        WindowKind::Standard,
        Rect {
            x: 0,
            y: 0,
            width: 600,
            height: 400,
        },
    );

    // Cross-app bounds and chrome mutations refused.
    assert_eq!(
        mgr.set_bounds(
            "app.beta",
            w_a,
            Rect {
                x: 5,
                y: 5,
                width: 300,
                height: 300,
            },
        ),
        Err(DesktopWindowError::WindowNotOwned { handle: w_a })
    );

    // System-wide queries refused without grant.
    let empty_grants = SessionGrants::default();
    assert_eq!(
        mgr.get_window_at_point(SessionRole::StandaloneHost, &empty_grants, 10, 10),
        Err(DesktopWindowError::SystemGrantRequired)
    );

    // Embedded guests are ALWAYS refused privileged system queries, even with the grant.
    let mut sys_grants = SessionGrants::default();
    sys_grants.capabilities.insert(GRANT_SYSTEM_QUERY.into());
    assert_eq!(
        mgr.get_window_at_point(SessionRole::EmbeddedGuest, &sys_grants, 10, 10),
        Err(DesktopWindowError::EmbeddedGuestRefused)
    );
    assert_eq!(
        mgr.get_frontmost_window(SessionRole::EmbeddedGuest, &sys_grants),
        Err(DesktopWindowError::EmbeddedGuestRefused)
    );
}
