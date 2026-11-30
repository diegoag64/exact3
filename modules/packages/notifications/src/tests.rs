use super::*;
use exact_module_schema::closure::{
    solve_closure, AppModulePlan, ArtifactKind, ArtifactPlan, EmbedMode, SymbolRef,
};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn local_only_links_zero_push_entitlements_and_remote_tap_without_navigate_is_preserved() {
    let s = schema();
    s.validate().unwrap();

    // Closure-scoped P9 check: local-only app gets zero aps-environment / NSE / push grants.
    let plan = AppModulePlan {
        app_id: "app.example".into(),
        target: Target::Ios,
        profile: DistributionProfile::AppStore,
        embed_mode: EmbedMode::Standalone,
        selected_providers: BTreeMap::new(),
        config_values: BTreeMap::new(),
        acknowledged_privileged: BTreeSet::new(),
        artifacts: vec![ArtifactPlan {
            kind: ArtifactKind::MainExecutable,
            id: "main".into(),
            reached_symbols: vec![SymbolRef::Operation {
                package_id: PACKAGE_ID.into(),
                name: "scheduleLocal".into(),
            }],
            link_ahead_slices: vec![],
            opted_in_activation_roots: vec![],
        }],
    };
    let local_only = solve_closure(&[&s], &plan).unwrap();
    assert!(local_only
        .linked_slices
        .iter()
        .all(|u| !u.link_unit.contains("push")));
    assert!(!local_only.contributions.iter().any(
        |c| matches!(c, BundleContribution::Entitlement { key, .. } if key == "aps-environment")
    ));
    assert!(local_only.embed.extension_targets.is_empty());

    // Cooperative hooks never claim sole delegate ownership.
    assert!(COOPERATIVE_HOOKS.iter().all(|h| h.cooperative_only));

    let mut center = NotificationCenterCore::default();
    center
        .upsert_channel("alerts", "Alerts", 4, Some("chime.caf".into()), true)
        .unwrap();
    center
        .schedule_local(LocalNotification {
            id: "n-1".into(),
            channel_id: "alerts".into(),
            title: "Reminder".into(),
            body: "Check status".into(),
            trigger: LocalTrigger::Calendar {
                hour: 9,
                minute: 30,
                repeats: true,
            },
            attachment_uri: None,
            data: json!({"item": 7}),
        })
        .unwrap();
    assert_eq!(center.delivered_ids(), vec!["n-1".to_string()]);
    assert!(center.clear_delivered("n-1"));

    // Remote push subscription + silent wake + tap WITHOUT `navigate` preserved (LLP 1172.016 E8).
    let sub = center
        .subscribe_push("apns-hex-token", Some(ApnsEnvironment::Sandbox), None)
        .unwrap();
    assert_eq!(sub.apns_environment, Some(ApnsEnvironment::Sandbox));

    let woke = center
        .receive_remote_push(RemotePushPayload {
            id: "push-silent-1".into(),
            content_available: true,
            title: None,
            navigate: None,
            data: json!({"sync": true}),
        })
        .unwrap();
    assert!(woke);
    assert_eq!(center.drain_silent_wakes().len(), 1);

    // Background action (`foreground: false`) and remote tap lacking `navigate` both delivered.
    center
        .handle_tap_or_action(NotificationActionEvent {
            notification_id: "push-1".into(),
            action_id: "mark-read".into(),
            foreground: false,
            navigate: None,
            data: json!({"thread": "t1"}),
        })
        .unwrap();
    let actions = center.drain_actions();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0]["foreground"], json!(false));
    assert!(actions[0]["navigate"].is_null());

    center.unsubscribe_push().unwrap();
    center.destroy();
}

#[test]
fn seeded_refuses_invalid_triggers_bad_vapid_and_post_destroy_calls() {
    let mut center = NotificationCenterCore::default();

    assert!(matches!(
        center.schedule_local(LocalNotification {
            id: "bad-repeat".into(),
            channel_id: "default".into(),
            title: "Too fast".into(),
            body: String::new(),
            trigger: LocalTrigger::AfterDelayMs {
                delay_ms: 5_000,
                repeats: true,
            },
            attachment_uri: None,
            data: Json::Null,
        }),
        Err(NotificationError::InvalidTrigger(_))
    ));

    assert_eq!(
        center.subscribe_push("tok", None, Some("short!bad".into())),
        Err(NotificationError::InvalidVapidKey)
    );
    assert_eq!(
        center.unsubscribe_push(),
        Err(NotificationError::NotSubscribed)
    );

    center.destroy();
    assert_eq!(
        center.upsert_channel("c2", "C2", 3, None, false),
        Err(NotificationError::Destroyed)
    );
}
