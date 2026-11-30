use super::*;

#[test]
fn tray_dock_autostart_second_instance_and_destroy_work() {
    schema().validate().unwrap();
    let mut shell = DesktopShellSession::default();
    shell
        .set_activation_policy(ActivationPolicy::Accessory)
        .unwrap();
    shell.set_autostart(true).unwrap();
    assert!(shell.autostart_enabled());
    shell.set_badge(Some("3".into())).unwrap();
    shell.set_progress(TaskbarProgress::Normal(0.65)).unwrap();
    shell
        .request_attention(AttentionKind::Informational)
        .unwrap();
    shell.cancel_attention();

    shell
        .create_tray_item(TrayItemSpec {
            id: "main-tray".into(),
            title: "Sync".into(),
            tooltip: "Status: synced".into(),
            template_icon: true,
            popover_window_id: Some(1),
            menu: vec![NativeMenuItem {
                id: "open".into(),
                label: "Open".into(),
                enabled: true,
            }],
        })
        .unwrap();
    assert_eq!(shell.tray_count(), 1);

    shell
        .on_second_instance(vec!["app".into(), "myapp://open/42".into()])
        .unwrap();
    assert_eq!(shell.second_instance_events().len(), 1);

    shell.relaunch().unwrap();
    assert!(shell.relaunch_requested());

    shell.destroy();
    assert_eq!(shell.tray_count(), 0);
}

#[test]
fn seeded_refuses_invalid_progress_duplicate_tray_bad_menu_and_post_destroy() {
    let mut shell = DesktopShellSession::default();
    assert_eq!(
        shell.set_progress(TaskbarProgress::Normal(1.5)),
        Err(DesktopShellError::InvalidProgress)
    );
    assert_eq!(
        shell.set_progress(TaskbarProgress::Error(f64::NAN)),
        Err(DesktopShellError::InvalidProgress)
    );

    assert!(matches!(
        shell.create_tray_item(TrayItemSpec {
            id: "t1".into(),
            title: "T".into(),
            tooltip: String::new(),
            template_icon: false,
            popover_window_id: None,
            menu: vec![NativeMenuItem {
                id: String::new(),
                label: "Broken".into(),
                enabled: true,
            }],
        }),
        Err(DesktopShellError::InvalidMenuItem(_))
    ));

    let valid = TrayItemSpec {
        id: "t1".into(),
        title: "T".into(),
        tooltip: String::new(),
        template_icon: false,
        popover_window_id: None,
        menu: vec![],
    };
    shell.create_tray_item(valid.clone()).unwrap();
    assert_eq!(
        shell.create_tray_item(valid),
        Err(DesktopShellError::DuplicateTrayId("t1".into()))
    );

    shell.destroy();
    assert_eq!(
        shell.set_autostart(false),
        Err(DesktopShellError::Destroyed)
    );
}
