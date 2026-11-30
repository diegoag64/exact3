use super::*;
use exact_module_schema::closure::{
    solve_closure, AppModulePlan, ArtifactKind, ArtifactPlan, EmbedMode, SymbolRef,
};
use std::collections::BTreeSet;

fn make_plan(
    target: Target,
    provider_override: Option<&str>,
    cfg: BTreeMap<String, String>,
) -> AppModulePlan {
    let mut selected_providers = BTreeMap::new();
    if let Some(p) = provider_override {
        selected_providers.insert(PACKAGE_ID.into(), p.into());
    }
    let mut config_values = BTreeMap::new();
    if !cfg.is_empty() {
        config_values.insert(PACKAGE_ID.into(), cfg);
    }
    AppModulePlan {
        app_id: "app.transit".into(),
        target,
        profile: DistributionProfile::Play,
        embed_mode: EmbedMode::Standalone,
        selected_providers,
        config_values,
        acknowledged_privileged: BTreeSet::new(),
        artifacts: vec![ArtifactPlan {
            kind: ArtifactKind::MainExecutable,
            id: "main".into(),
            reached_symbols: vec![SymbolRef::View {
                package_id: PACKAGE_ID.into(),
                name: "MapView".into(),
            }],
            link_ahead_slices: vec![],
            opted_in_activation_roots: vec![],
        }],
    }
}

#[test]
fn closure_scoped_providers_isolate_mapkit_maplibre_and_opt_in_google_maps() {
    let s = schema();
    s.validate().unwrap();

    // 1. Apple iOS default selects MapKit with ZERO API keys and ZERO styleUrl required.
    let ios = solve_closure(&[&s], &make_plan(Target::Ios, None, BTreeMap::new())).unwrap();
    assert_eq!(ios.linked_slices.iter().next().unwrap().provider, "mapkit");
    assert!(ios.contributions.is_empty());

    // 2. Android default selects MapLibre with styleUrl, linking ZERO Google Maps Maven repos or keys.
    let mut ml_cfg = BTreeMap::new();
    ml_cfg.insert("styleUrl".into(), "https://tiles.example/style.json".into());
    let android_ml = solve_closure(&[&s], &make_plan(Target::Android, None, ml_cfg)).unwrap();
    assert_eq!(
        android_ml.linked_slices.iter().next().unwrap().provider,
        "maplibre"
    );
    assert!(android_ml.contributions.is_empty());

    // 3. Android opt-in Google Maps selects `google-maps` with apiKey and needs ZERO MapLibre styleUrl.
    let mut gm_cfg = BTreeMap::new();
    gm_cfg.insert("googleMaps.apiKey".into(), "AIza-example-key".into());
    let android_gm = solve_closure(
        &[&s],
        &make_plan(Target::Android, Some("google-maps"), gm_cfg),
    )
    .unwrap();
    assert_eq!(
        android_gm.linked_slices.iter().next().unwrap().provider,
        "google-maps"
    );
    assert!(android_gm
        .contributions
        .iter()
        .any(|c| matches!(c, BundleContribution::AndroidMavenRepo { .. })));

    // Keyed element diffing + projection + clean destroy.
    let cam = CameraPosition {
        center: LatLng {
            latitude: 37.4419,
            longitude: -122.1430,
        },
        zoom: 12.0,
        bearing: 0.0,
        pitch: 0.0,
    };
    let (cx, cy) = project_to_screen(cam, cam.center, 800.0, 600.0);
    assert!((cx - 400.0).abs() < 0.001 && (cy - 300.0).abs() < 0.001);

    let mut sess = MapSession::mount(
        MapProvider::Maplibre,
        Some("https://tiles.example/style.json"),
        None,
        None,
        cam,
    )
    .unwrap();
    let d1 = sess
        .reconcile_elements(vec![MapElement::Marker {
            key: "m1".into(),
            position: cam.center,
            title: Some("Station".into()),
            cluster_group: None,
        }])
        .unwrap();
    assert_eq!(d1.added, vec!["m1"]);
    let d2 = sess.reconcile_elements(vec![]).unwrap();
    assert_eq!(d2.removed, vec!["m1"]);
    sess.destroy();
}

#[test]
fn seeded_refuses_missing_maplibre_style_empty_google_api_key_and_null_strings() {
    let s = schema();

    // Build-time refusal when MapLibre target omits styleUrl.
    let err = solve_closure(&[&s], &make_plan(Target::Android, None, BTreeMap::new())).unwrap_err();
    assert!(err.iter().any(|e| e.message.contains("styleUrl")));

    // Runtime pre-mount refusal on empty or "null" dynamic styleUrl.
    assert!(matches!(
        validate_mount_config(MapProvider::Maplibre, Some(""), None, None),
        Err(MapsError::MissingStyleSource(_))
    ));
    assert!(matches!(
        validate_mount_config(MapProvider::Maplibre, Some("null"), None, None),
        Err(MapsError::MissingStyleSource(_))
    ));

    // Runtime refusal on empty or "null" Google Maps API key.
    assert!(matches!(
        validate_mount_config(MapProvider::GoogleMaps, None, None, Some("")),
        Err(MapsError::InvalidApiKey(_))
    ));
    assert!(matches!(
        validate_mount_config(MapProvider::GoogleMaps, None, None, Some("null")),
        Err(MapsError::InvalidApiKey(_))
    ));
}
