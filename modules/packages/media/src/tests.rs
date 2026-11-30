use super::*;
use exact_module_schema::closure::{
    solve_closure, AppModulePlan, ArtifactKind, ArtifactPlan, EmbedMode, SymbolRef,
};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn audio_only_closure_links_zero_camera_units_and_pcm_tap_reports_gaps() {
    let s = schema();
    s.validate().unwrap();

    // `1172.008.000/closure-scoped-providers`: audio-only links ZERO camera units or grants.
    let plan = AppModulePlan {
        app_id: "app.audio-notes".into(),
        target: Target::Ios,
        profile: DistributionProfile::AppStore,
        embed_mode: EmbedMode::Standalone,
        selected_providers: BTreeMap::new(),
        config_values: BTreeMap::new(),
        acknowledged_privileged: BTreeSet::new(),
        artifacts: vec![ArtifactPlan {
            kind: ArtifactKind::MainExecutable,
            id: "main".into(),
            reached_symbols: vec![
                SymbolRef::Operation {
                    package_id: PACKAGE_ID.into(),
                    name: "startAudioRecording".into(),
                },
                SymbolRef::Stream {
                    package_id: PACKAGE_ID.into(),
                    name: "pcmTap".into(),
                },
            ],
            link_ahead_slices: vec![],
            opted_in_activation_roots: vec![],
        }],
    };
    let resolved = solve_closure(&[&s], &plan).unwrap();
    assert!(resolved
        .linked_slices
        .iter()
        .all(|ls| !ls.link_unit.contains("camera")));
    assert!(!resolved.grants.contains(&GrantSpec::Capability {
        name: "media.camera".into()
    }));
    assert!(!resolved.contributions.iter().any(|c| matches!(
        c,
        BundleContribution::InfoPlist { key, .. } if key == "NSCameraUsageDescription"
    )));

    // Simultaneous audio+video with millisecond duration + fragmented MP4 + PCM ring overrun Gap.
    let mut cap = CaptureSession::new(2);
    cap.start_recording(true, true, AudioCodec::Rfc6716Voice, 1_000)
        .unwrap();
    for seq in 1..=5 {
        cap.push_pcm_chunk(PcmChunk {
            seq,
            sample_rate_hz: 48_000,
            channels: 1,
            duration_ms: 20,
            peak_permille: 420,
        })
        .unwrap();
    }
    let drained = cap.drain_pcm_tap(16);
    assert!(drained.iter().any(|item| matches!(
        item,
        LossTolerantRecord::Gap {
            dropped_count: 3,
            ..
        }
    )));

    let out = cap.stop_recording(4_250).unwrap();
    assert_eq!(out.duration_ms, 3_250);
    assert!(out.has_audio && out.has_video && out.fragmented_mp4);

    cap.destroy();
}

#[test]
fn seeded_refuses_empty_track_config_double_start_and_post_destroy() {
    let mut cap = CaptureSession::new(4);
    assert!(matches!(
        cap.start_recording(false, false, AudioCodec::Aac, 0),
        Err(MediaError::InvalidConfig(_))
    ));
    cap.start_recording(true, false, AudioCodec::Aac, 10)
        .unwrap();
    assert_eq!(
        cap.start_recording(true, false, AudioCodec::Aac, 20),
        Err(MediaError::AlreadyRecording)
    );
    cap.destroy();
    assert_eq!(cap.stop_recording(30), Err(MediaError::Destroyed));
}
