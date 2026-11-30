use super::*;
use exact_module_schema::closure::{
    solve_closure, AppModulePlan, ArtifactKind, ArtifactPlan, EmbedMode, SymbolRef,
};
use exact_subtle_crypto::Ed25519SeedKeyPair;
use std::collections::BTreeSet;

fn make_plan(profile: DistributionProfile) -> AppModulePlan {
    let mut cfg = BTreeMap::new();
    cfg.insert(
        "desktopUpdate.feedUrl".into(),
        "https://updates.example/direct.json".into(),
    );
    AppModulePlan {
        app_id: "app.studio".into(),
        target: Target::Macos,
        profile,
        embed_mode: EmbedMode::Standalone,
        selected_providers: BTreeMap::new(),
        config_values: [(PACKAGE_ID.into(), cfg)].into_iter().collect(),
        acknowledged_privileged: BTreeSet::new(),
        artifacts: vec![ArtifactPlan {
            kind: ArtifactKind::MainExecutable,
            id: "main".into(),
            reached_symbols: vec![SymbolRef::Operation {
                package_id: PACKAGE_ID.into(),
                name: "checkForUpdates".into(),
            }],
            link_ahead_slices: vec![],
            opted_in_activation_roots: vec![],
        }],
    }
}

#[test]
fn direct_profile_admits_verified_envelope_and_state_compatible_rollback() {
    let s = schema();
    s.validate().unwrap();
    solve_closure(&[&s], &make_plan(DistributionProfile::Direct)).unwrap();

    let kp = Ed25519SeedKeyPair::from_seed([0x22u8; 32]).unwrap();
    let mut keys = BTreeMap::new();
    let mut pk = [0u8; 32];
    pk.copy_from_slice(kp.public_key_bytes());
    keys.insert("key-2026-q4".into(), pk);

    let now = 1_800_000_000i64;
    let trust = TrustDocument {
        issued_at_secs: now - 3600,
        expires_at_secs: now + 30 * 86_400,
        signing_keys: keys,
    };
    let artifact = b"signed-desktop-binary-payload";
    let digest_hex: String = Sha256::digest(artifact)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let desc = UpdateDescriptor {
        channel: "stable".into(),
        version: "2.1.0".into(),
        seq: 12,
        issued_at_secs: now - 600,
        artifact_url: "https://updates.example/app-2.1.0.dmg".into(),
        artifact_sha256_hex: digest_hex,
        release_notes: "Faster startup".into(),
        state_compat: StateCompatibility {
            min_readable_state_version: 2,
            max_readable_state_version: 3,
            writes_state_version: 3,
        },
    };
    let sig = kp
        .sign(&canonical_descriptor_bytes(&desc))
        .unwrap()
        .to_vec();
    let env = SignedUpdateEnvelope {
        key_id: "key-2026-q4".into(),
        descriptor: desc.clone(),
        signature: sig,
    };

    verify_update_envelope(DistributionProfile::Direct, &trust, &env, 11, now).unwrap();
    verify_downloaded_artifact(&desc, artifact).unwrap();
    check_rollback_eligibility(&desc.state_compat, 3).unwrap();
}

#[test]
fn seeded_refuses_non_direct_profiles_stale_rollback_tamper_and_incompatible_state() {
    let s = schema();

    // Every non-direct profile MUST be refused at build time (LLP 1172.014 E7).
    for profile in [
        DistributionProfile::AppStore,
        DistributionProfile::Play,
        DistributionProfile::Enterprise,
        DistributionProfile::AppDrop,
        DistributionProfile::MicrosoftStore,
        DistributionProfile::Flatpak,
    ] {
        assert!(
            solve_closure(&[&s], &make_plan(profile)).is_err(),
            "profile {profile:?} must be refused for @exact/desktop-update"
        );
    }

    let kp = Ed25519SeedKeyPair::from_seed([0x33u8; 32]).unwrap();
    let mut keys = BTreeMap::new();
    let mut pk = [0u8; 32];
    pk.copy_from_slice(kp.public_key_bytes());
    keys.insert("k1".into(), pk);

    let now = 1_800_000_000i64;
    let trust = TrustDocument {
        issued_at_secs: now - 3600,
        expires_at_secs: now + 30 * 86_400,
        signing_keys: keys,
    };
    let desc = UpdateDescriptor {
        channel: "stable".into(),
        version: "2.0.0".into(),
        seq: 10,
        issued_at_secs: now - 100,
        artifact_url: "https://updates.example/app.dmg".into(),
        artifact_sha256_hex: "00".repeat(32),
        release_notes: String::new(),
        state_compat: StateCompatibility {
            min_readable_state_version: 1,
            max_readable_state_version: 2,
            writes_state_version: 2,
        },
    };
    let sig = kp
        .sign(&canonical_descriptor_bytes(&desc))
        .unwrap()
        .to_vec();
    let env = SignedUpdateEnvelope {
        key_id: "k1".into(),
        descriptor: desc.clone(),
        signature: sig,
    };

    // Anti-rollback sequence floor refusal (offered seq 10 <= floor 10).
    assert_eq!(
        verify_update_envelope(DistributionProfile::Direct, &trust, &env, 10, now),
        Err(DesktopUpdateError::RollbackSequenceRefused {
            current_floor: 10,
            offered: 10
        })
    );

    // Stale outer descriptor refused (>24h old).
    assert!(matches!(
        verify_update_envelope(
            DistributionProfile::Direct,
            &trust,
            &env,
            9,
            now + DESCRIPTOR_FRESHNESS_SECS + 1000
        ),
        Err(DesktopUpdateError::DescriptorStale { .. })
    ));

    // Tampered artifact digest refused.
    assert_eq!(
        verify_downloaded_artifact(&desc, b"tampered-binary"),
        Err(DesktopUpdateError::ArtifactDigestMismatch)
    );

    // Rollback to older shell that can only read state v2 when v3 is on disk MUST be refused.
    assert_eq!(
        check_rollback_eligibility(&desc.state_compat, 3),
        Err(DesktopUpdateError::IncompatibleStateRollback {
            on_disk_version: 3,
            fallback_max: 2
        })
    );
}
