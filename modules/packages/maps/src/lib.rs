//! `@exact/maps`: Declarative cross-platform map view with build-time provider selection
//! (`mapkit` default on Apple, `maplibre` default on Android/Web with mandatory style/tile
//! source validation, and opt-in `google-maps` alternate link root on Android)
//! (LLP 1172.008.000 §3.6, `1172.008.000/closure-scoped-providers`).
//!
//! Unselected providers link zero bytes, require zero configuration keys, and carry zero
//! receipts. Embedded painted Windows/Linux map views remain declared refusals gated on
//! LLP 1185.003 E1.
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::f64::consts::PI;

pub const PACKAGE_ID: &str = "@exact/maps";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MapProvider {
    Mapkit,
    Maplibre,
    GoogleMaps,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LatLng {
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraPosition {
    pub center: LatLng,
    pub zoom: f64,
    pub bearing: f64,
    pub pitch: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MapElement {
    Marker {
        key: String,
        position: LatLng,
        title: Option<String>,
        cluster_group: Option<String>,
    },
    Polyline {
        key: String,
        points: Vec<LatLng>,
    },
    Polygon {
        key: String,
        ring: Vec<LatLng>,
    },
    Circle {
        key: String,
        center: LatLng,
        radius_m: f64,
    },
    GeoJson {
        key: String,
        source: String,
    },
    TileLayer {
        key: String,
        template_url: String,
    },
}

impl MapElement {
    pub fn key(&self) -> &str {
        match self {
            MapElement::Marker { key, .. }
            | MapElement::Polyline { key, .. }
            | MapElement::Polygon { key, .. }
            | MapElement::Circle { key, .. }
            | MapElement::GeoJson { key, .. }
            | MapElement::TileLayer { key, .. } => key,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElementDiff {
    pub added: Vec<String>,
    pub updated: Vec<String>,
    pub removed: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MapsError {
    Destroyed,
    MissingStyleSource(String),
    InvalidApiKey(String),
    InvalidCamera(String),
}

/// Validates provider-specific runtime mount config before mounting `<map>`
/// (LLP 1172.008.000 §3.6: catches dynamic empty `styleUrl`, empty Google `apiKey`, and `"null"`).
pub fn validate_mount_config(
    provider: MapProvider,
    style_url: Option<&str>,
    offline_style_pack: Option<&str>,
    google_api_key: Option<&str>,
) -> Result<(), MapsError> {
    match provider {
        MapProvider::Mapkit => Ok(()),
        MapProvider::Maplibre => {
            let has_style = style_url
                .map(str::trim)
                .is_some_and(|s| !s.is_empty() && s != "null");
            let has_pack = offline_style_pack
                .map(str::trim)
                .is_some_and(|s| !s.is_empty() && s != "null");
            if !has_style && !has_pack {
                return Err(MapsError::MissingStyleSource(
                    "MapLibre requires a non-empty styleUrl or bundled offline style pack".into(),
                ));
            }
            Ok(())
        }
        MapProvider::GoogleMaps => {
            let valid_key = google_api_key
                .map(str::trim)
                .is_some_and(|k| !k.is_empty() && k != "null");
            if !valid_key {
                return Err(MapsError::InvalidApiKey(
                    "Google Maps provider requires a non-empty googleMaps.apiKey".into(),
                ));
            }
            Ok(())
        }
    }
}

/// Web Mercator screen projection (`project_to_screen` / `unproject_from_screen`).
pub fn project_to_screen(
    camera: CameraPosition,
    coord: LatLng,
    viewport_w: f64,
    viewport_h: f64,
) -> (f64, f64) {
    let scale = 256.0 * 2.0_f64.powf(camera.zoom);
    let to_world = |ll: LatLng| -> (f64, f64) {
        let x = (ll.longitude + 180.0) / 360.0 * scale;
        let lat_rad = ll.latitude.clamp(-85.0511, 85.0511).to_radians();
        let y = (1.0 - (lat_rad.tan() + 1.0 / lat_rad.cos()).ln() / PI) / 2.0 * scale;
        (x, y)
    };
    let (cx, cy) = to_world(camera.center);
    let (px, py) = to_world(coord);
    (viewport_w / 2.0 + (px - cx), viewport_h / 2.0 + (py - cy))
}

/// Session-scoped map view state supporting keyed child diffing and clean `destroy()`
/// (closing Android `MapView.onDestroy()` surface leaks).
pub struct MapSession {
    provider: MapProvider,
    destroyed: bool,
    camera: CameraPosition,
    elements: BTreeMap<String, MapElement>,
}

impl MapSession {
    pub fn mount(
        provider: MapProvider,
        style_url: Option<&str>,
        offline_style_pack: Option<&str>,
        google_api_key: Option<&str>,
        initial_camera: CameraPosition,
    ) -> Result<Self, MapsError> {
        validate_mount_config(provider, style_url, offline_style_pack, google_api_key)?;
        if !initial_camera.zoom.is_finite() || !(0.0..=24.0).contains(&initial_camera.zoom) {
            return Err(MapsError::InvalidCamera("zoom must be in 0..=24".into()));
        }
        Ok(Self {
            provider,
            destroyed: false,
            camera: initial_camera,
            elements: BTreeMap::new(),
        })
    }

    pub fn provider(&self) -> MapProvider {
        self.provider
    }

    pub fn camera(&self) -> CameraPosition {
        self.camera
    }

    pub fn reconcile_elements(&mut self, next: Vec<MapElement>) -> Result<ElementDiff, MapsError> {
        if self.destroyed {
            return Err(MapsError::Destroyed);
        }
        let mut next_map = BTreeMap::new();
        for el in next {
            next_map.insert(el.key().to_string(), el);
        }
        let mut diff = ElementDiff {
            added: vec![],
            updated: vec![],
            removed: vec![],
        };
        for (k, v) in &next_map {
            match self.elements.get(k) {
                None => diff.added.push(k.clone()),
                Some(prev) if prev != v => diff.updated.push(k.clone()),
                Some(_) => {}
            }
        }
        for k in self.elements.keys() {
            if !next_map.contains_key(k) {
                diff.removed.push(k.clone());
            }
        }
        self.elements = next_map;
        Ok(diff)
    }

    pub fn animate_to(&mut self, camera: CameraPosition) -> Result<(), MapsError> {
        if self.destroyed {
            return Err(MapsError::Destroyed);
        }
        if !camera.zoom.is_finite() || !(0.0..=24.0).contains(&camera.zoom) {
            return Err(MapsError::InvalidCamera("zoom must be in 0..=24".into()));
        }
        self.camera = camera;
        Ok(())
    }

    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.elements.clear();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Cross-platform declarative maps with build-time MapKit, MapLibre, and opt-in Android Google Maps providers."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![ShapeDecl {
            name: "Camera".into(),
            fields: vec![
                FieldDecl {
                    name: "latitude".into(),
                    ty: TypeRef::Float {
                        min: Some(-90.0),
                        max: Some(90.0),
                    },
                    optional: false,
                    doc: "Center latitude.".into(),
                },
                FieldDecl {
                    name: "longitude".into(),
                    ty: TypeRef::Float {
                        min: Some(-180.0),
                        max: Some(180.0),
                    },
                    optional: false,
                    doc: "Center longitude.".into(),
                },
                FieldDecl {
                    name: "zoom".into(),
                    ty: TypeRef::Float {
                        min: Some(0.0),
                        max: Some(24.0),
                    },
                    optional: false,
                    doc: "Zoom level.".into(),
                },
            ],
            doc: "Map camera position.".into(),
        }],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "view".into(),
            link_unit: "exact_pkg_maps_view".into(),
            shared_rust_core: Some("exact-pkg-maps".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Declarative map view with markers, polylines, polygons, GeoJSON, and camera commands."
                .into(),
        }],
        providers: vec![
            ProviderDecl {
                name: "mapkit".into(),
                default_for_targets: vec![Target::Ios, Target::Macos, Target::Tvos],
                targets: vec![
                    supported(Target::Ios, "MapKitView"),
                    supported(Target::Macos, "MapKitView"),
                    supported(Target::Tvos, "MapKitView"),
                    refused(Target::Android, "MapKit is an Apple-only framework; use maplibre or google-maps on Android."),
                    refused(Target::Web, "MapKit native view is Apple-only; use maplibre on Web."),
                    refused(Target::Linux, "MapKit is Apple-only."),
                    refused(Target::Windows, "MapKit is Apple-only."),
                ],
                contributions: vec![],
                required_config_keys: vec![],
            },
            ProviderDecl {
                name: "maplibre".into(),
                default_for_targets: vec![Target::Android, Target::Web],
                targets: vec![
                    supported(Target::Android, "MapLibreAndroidView"),
                    supported(Target::Web, "MapLibreGlJs"),
                    supported(Target::Ios, "MapLibreNativeApple"),
                    supported(Target::Macos, "MapLibreNativeApple"),
                    refused(Target::Tvos, "MapLibre native tvOS target uses mapkit by default."),
                    refused(Target::Windows, "Embedded MapLibre Native view is gated on LLP 1185.003 E1."),
                    refused(Target::Linux, "Embedded MapLibre Native view is gated on LLP 1185.003 E1."),
                ],
                contributions: vec![],
                required_config_keys: vec!["styleUrl".into()],
            },
            ProviderDecl {
                name: "google-maps".into(),
                default_for_targets: vec![],
                targets: vec![
                    supported(Target::Android, "GoogleMapsAndroidSdk"),
                    refused(Target::Ios, "Use mapkit or maplibre on iOS."),
                    refused(Target::Macos, "Use mapkit or maplibre on macOS."),
                    refused(Target::Tvos, "Use mapkit on tvOS."),
                    refused(Target::Web, "Use maplibre on Web."),
                    refused(Target::Linux, "Google Maps SDK is Android-only here."),
                    refused(Target::Windows, "Google Maps SDK is Android-only here."),
                ],
                contributions: vec![BundleContribution::AndroidMavenRepo {
                    url: "https://dl.google.com/dl/android/maven2".into(),
                }],
                required_config_keys: vec!["googleMaps.apiKey".into()],
            },
        ],
        operations: vec![],
        published_values: vec![],
        streams: vec![],
        views: vec![ViewDecl {
            name: "MapView".into(),
            slice: "view".into(),
            props: vec![FieldDecl {
                name: "styleUrl".into(),
                ty: TypeRef::Option {
                    inner: Box::new(TypeRef::String {
                        max_bytes: Some(2048),
                    }),
                },
                optional: true,
                doc: "Tile/style source URL required when provider is maplibre.".into(),
            }],
            commands: vec![
                ViewCommandDecl {
                    name: "animateTo".into(),
                    args: vec![FieldDecl {
                        name: "camera".into(),
                        ty: TypeRef::Named {
                            name: "Camera".into(),
                        },
                        optional: false,
                        doc: "Target camera position.".into(),
                    }],
                    replay: ViewReplayPolicy::CoalesceLatest,
                    doc: "Animate camera smoothly to target position.".into(),
                },
                ViewCommandDecl {
                    name: "flyTo".into(),
                    args: vec![FieldDecl {
                        name: "camera".into(),
                        ty: TypeRef::Named {
                            name: "Camera".into(),
                        },
                        optional: false,
                        doc: "Target camera position.".into(),
                    }],
                    replay: ViewReplayPolicy::CoalesceLatest,
                    doc: "Fly camera arc to target position.".into(),
                },
            ],
            events: vec![ViewEventDecl {
                name: "regionchange".into(),
                payload: TypeRef::Named {
                    name: "Camera".into(),
                },
                doc: "Fired when map camera region settles.".into(),
            }],
            grants: vec![],
            doc: "Declarative cross-platform map view.".into(),
        }],
        activation_roots: vec![],
    }
}

#[derive(Clone, Default)]
pub struct MapsReducer;

fn supported(target: Target, binding: &str) -> TargetSupport {
    TargetSupport {
        target,
        supported: true,
        min_os: None,
        refusal_reason: None,
        binding: Some(binding.into()),
        predicates: vec![],
        receipt_class: ReceiptClass::Unattended,
    }
}

fn refused(target: Target, reason: &str) -> TargetSupport {
    TargetSupport {
        target,
        supported: false,
        min_os: None,
        refusal_reason: Some(reason.into()),
        binding: None,
        predicates: vec![],
        receipt_class: ReceiptClass::Unattended,
    }
}

impl L1Reducer for MapsReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "camera": { "latitude": 37.4419, "longitude": -122.1430, "zoom": 12.0 } }),
            durable: json!({}),
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        _env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let mut next = state.clone();
        if let ReducerInput::ViewInput {
            command_name,
            payload,
            ..
        } = input
        {
            if command_name == "animateTo" || command_name == "flyTo" {
                next.session["camera"] = payload.clone();
            }
        }
        (next, vec![])
    }
}
