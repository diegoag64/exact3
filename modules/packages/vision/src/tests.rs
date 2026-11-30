use super::*;
use exact_module_schema::closure::{
    solve_closure, AppModulePlan, ArtifactKind, ArtifactPlan, EmbedMode, SymbolRef,
};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn barcode_only_links_zero_face_or_text_slices_and_downsampling_caps_size() {
    let s = schema();
    s.validate().unwrap();

    let plan = AppModulePlan {
        app_id: "app.scan".into(),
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
                name: "detectBarcodes".into(),
            }],
            link_ahead_slices: vec![],
            opted_in_activation_roots: vec![],
        }],
    };
    let resolved = solve_closure(&[&s], &plan).unwrap();
    assert_eq!(resolved.linked_slices.len(), 1);
    assert_eq!(
        resolved.linked_slices.iter().next().unwrap().slice,
        "barcode"
    );

    assert_eq!(
        compute_bounded_dimensions(6000, 4000, 2048).unwrap(),
        (2048, 1365)
    );
    let apple = normalize_face_pose(true, -15.0, 5.0, 2.0, 0.9, 0.8).unwrap();
    let android = normalize_face_pose(false, 15.0, 5.0, 2.0, 0.9, 0.8).unwrap();
    assert_eq!(apple.yaw_deg, android.yaw_deg);

    let mut vis = VisionSession::default();
    vis.set_cpu_only_fallback(true);
    assert!(vis.cpu_only_fallback());
    vis.set_rotation(FrameRotationDeg::Deg90).unwrap();
    vis.enable_script_pack(OcrScriptPack::Japanese).unwrap();
    vis.check_ocr_script(OcrScriptPack::Japanese).unwrap();
    vis.destroy();
}

#[test]
fn seeded_refuses_zero_dimensions_uninstalled_ocr_script_and_bad_pose() {
    assert!(matches!(
        compute_bounded_dimensions(0, 100, 1024),
        Err(VisionError::InvalidImageDimensions { .. })
    ));
    let vis = VisionSession::default();
    assert_eq!(
        vis.check_ocr_script(OcrScriptPack::Chinese),
        Err(VisionError::ScriptPackNotInstalled(OcrScriptPack::Chinese))
    );
    assert_eq!(
        normalize_face_pose(false, f32::NAN, 0.0, 0.0, 0.5, 0.5),
        Err(VisionError::InvalidPose)
    );
}
