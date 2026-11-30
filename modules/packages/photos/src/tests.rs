use super::*;
use exact_module_schema::closure::{
    solve_closure, AppModulePlan, ArtifactKind, ArtifactPlan, EmbedMode, SymbolRef,
};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn picker_only_needs_zero_library_grants_and_valid_mediastore_uris_pass() {
    let s = schema();
    s.validate().unwrap();

    let plan = AppModulePlan {
        app_id: "app.gallery".into(),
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
                name: "pickMedia".into(),
            }],
            link_ahead_slices: vec![],
            opted_in_activation_roots: vec![],
        }],
    };
    let resolved = solve_closure(&[&s], &plan).unwrap();
    assert!(resolved.grants.is_empty());
    assert!(resolved.contributions.is_empty());

    assert_eq!(
        validate_android_media_uri("content://media/external/images/media/42"),
        Ok(MediaKind::Image)
    );
    assert_eq!(
        validate_android_media_uri("content://media/external/video/media/99"),
        Ok(MediaKind::Video)
    );
    assert_eq!(
        validate_android_media_uri(
            "content://media/picker/0/com.android.providers.media.photopicker/media/100001"
        ),
        Ok(MediaKind::Image)
    );

    let mut sess = PhotosSession::default();
    sess.begin_load(1, Some("content://media/external/images/media/42"))
        .unwrap();
    assert_eq!(sess.in_flight_count(), 1);
    assert!(sess.cancel_load(1));
    sess.destroy();
    assert_eq!(sess.begin_load(2, None), Err(PhotosError::Destroyed));
}

#[test]
fn seeded_refuses_arbitrary_content_authorities_traversal_and_file_uris() {
    for bad in [
        "content://com.android.contacts/contacts/1",
        "content://settings/secure/android_id",
        "content://media/external/images/media/../secret",
        "content://media/external/images/media/42?projection=*",
        "file:///data/data/com.example/databases/app.db",
    ] {
        assert!(
            matches!(
                validate_android_media_uri(bad),
                Err(PhotosError::UnsafeMediaUri(_))
            ),
            "must refuse unsafe URI {bad}"
        );
    }
}
