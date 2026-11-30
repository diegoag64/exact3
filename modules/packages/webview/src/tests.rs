use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "exact3-webview-{tag}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn persistent_partition_survives_relaunch_and_enforces_isolated_messaging() {
    let s = schema();
    s.validate().unwrap();

    let dir = temp_dir("persist");
    let store = PartitionStore::new(&dir);
    let mut grants = SessionGrants::default();
    grants.capabilities.insert(GRANT_ATTACH.into());
    grants.capabilities.insert(GRANT_ADMIN.into());

    // Launch 1: attach persistent partition and write site data.
    let key = PartitionKey {
        app_id: "app.alpha".into(),
        partition_id: "profile-main".into(),
    };
    let mut sess1 = WebViewSession::new("app.alpha", 1, 1);
    let h1 = sess1
        .attach_persistent(&store, &grants, key.clone(), "https://app.example")
        .unwrap();
    let data_file = dir
        .join("app.alpha")
        .join("profile-main")
        .join("cookies.db");
    fs::write(&data_file, b"cookie-jar").unwrap();
    sess1
        .post_isolated_message(h1, "https://app.example", "sync", json!({"ok": true}))
        .unwrap();
    assert_eq!(sess1.messages(h1).unwrap().len(), 1);
    sess1.destroy();
    assert_eq!(sess1.live_count(), 0);

    // Relaunch: no mounted WebView required to list, clear, and delete persistent partition.
    let listed = store
        .list_partitions("app.alpha", &grants, "app.alpha")
        .unwrap();
    assert_eq!(listed, vec!["profile-main".to_string()]);
    assert!(data_file.exists());

    store
        .clear_partition_data(
            "app.alpha",
            &grants,
            &PartitionKind::Persistent(key.clone()),
        )
        .unwrap();
    assert!(!data_file.exists());
    assert_eq!(
        store
            .list_partitions("app.alpha", &grants, "app.alpha")
            .unwrap(),
        vec!["profile-main".to_string()]
    );

    store
        .delete_partition("app.alpha", &grants, &PartitionKind::Persistent(key))
        .unwrap();
    assert!(store
        .list_partitions("app.alpha", &grants, "app.alpha")
        .unwrap()
        .is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn seeded_refuses_cross_app_access_missing_grants_ephemeral_admin_and_origin_spoof() {
    let dir = temp_dir("security");
    let store = PartitionStore::new(&dir);

    let mut both_grants = SessionGrants::default();
    both_grants.capabilities.insert(GRANT_ATTACH.into());
    both_grants.capabilities.insert(GRANT_ADMIN.into());

    let mut attach_only = SessionGrants::default();
    attach_only.capabilities.insert(GRANT_ATTACH.into());

    let alpha_key = PartitionKey {
        app_id: "app.alpha".into(),
        partition_id: "vault".into(),
    };
    store
        .ensure_persistent_for_attach("app.alpha", &both_grants, &alpha_key)
        .unwrap();

    // Cross-appId attach, list, clear, and delete ALL refused even when caller holds both grants.
    assert!(matches!(
        store.ensure_persistent_for_attach("app.beta", &both_grants, &alpha_key),
        Err(WebViewError::CrossAppPartitionRefused { .. })
    ));
    assert!(matches!(
        store.list_partitions("app.beta", &both_grants, "app.alpha"),
        Err(WebViewError::CrossAppPartitionRefused { .. })
    ));
    assert!(matches!(
        store.delete_partition(
            "app.beta",
            &both_grants,
            &PartitionKind::Persistent(alpha_key.clone())
        ),
        Err(WebViewError::CrossAppPartitionRefused { .. })
    ));

    // Attach grant alone cannot run admin operations.
    assert_eq!(
        store.list_partitions("app.alpha", &attach_only, "app.alpha"),
        Err(WebViewError::GrantDenied(GRANT_ADMIN))
    );

    // Ephemeral partition refuses disk administration.
    let mut sess = WebViewSession::new("app.alpha", 7, 2);
    let (h, eph) = sess.create_ephemeral("https://trusted.example").unwrap();
    assert_eq!(
        store.clear_partition_data("app.alpha", &both_grants, &eph),
        Err(WebViewError::EphemeralAdminRefused)
    );
    assert_eq!(
        store.delete_partition("app.alpha", &both_grants, &eph),
        Err(WebViewError::EphemeralAdminRefused)
    );

    // Origin mismatch on isolated postMessage refused.
    assert!(matches!(
        sess.post_isolated_message(h, "https://attacker.example", "ch", json!({})),
        Err(WebViewError::MessageOriginRefused { .. })
    ));

    // Two sessions with the same view index receive distinct (session, generation, view_id) handles.
    let mut sess2 = WebViewSession::new("app.alpha", 8, 1);
    let (h2, _) = sess2.create_ephemeral("https://trusted.example").unwrap();
    assert_ne!(h, h2);

    let _ = fs::remove_dir_all(&dir);
}
