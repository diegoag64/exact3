//! `@exact/location`: Merged geolocation and geofencing on one per-session provider
//! with a registered host coordinator, multi-watcher option merging, timestamped
//! geofence delivery, and package-replace/mode-change re-arming (LLP 1172.008.000 §3.6).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;

pub const PACKAGE_ID: &str = "@exact/location";
const EARTH_RADIUS_M: f64 = 6_371_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Accuracy {
    Coarse,
    Balanced,
    High,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchOptions {
    pub accuracy: Accuracy,
    pub interval_ms: u32,
    pub distance_filter_m: u32,
    pub background: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Coordinate {
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GeofenceRegion {
    pub id: String,
    pub center: Coordinate,
    pub radius_m: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GeofenceTransition {
    Enter,
    Exit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeofenceEvent {
    pub region_id: String,
    pub transition: GeofenceTransition,
    pub timestamp_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocationError {
    Destroyed,
    InvalidCoordinate,
    InvalidRadius,
    InvalidRegionId,
}

pub fn validate_coordinate(c: Coordinate) -> Result<(), LocationError> {
    if !c.latitude.is_finite()
        || !c.longitude.is_finite()
        || !(-90.0..=90.0).contains(&c.latitude)
        || !(-180.0..=180.0).contains(&c.longitude)
    {
        return Err(LocationError::InvalidCoordinate);
    }
    Ok(())
}

/// Computes geodesic Haversine distance in meters between two WGS-84 coordinates.
pub fn haversine_meters(a: Coordinate, b: Coordinate) -> f64 {
    let d_lat = (b.latitude - a.latitude).to_radians();
    let d_lon = (b.longitude - a.longitude).to_radians();
    let lat1 = a.latitude.to_radians();
    let lat2 = b.latitude.to_radians();
    let sin_dlat = (d_lat / 2.0).sin();
    let sin_dlon = (d_lon / 2.0).sin();
    let h = sin_dlat * sin_dlat + lat1.cos() * lat2.cos() * sin_dlon * sin_dlon;
    2.0 * EARTH_RADIUS_M * h.clamp(0.0, 1.0).sqrt().asin()
}

/// Merges multiple active watchers' options into the tightest hardware request
/// (highest accuracy, shortest interval, smallest distance filter, background union).
pub fn merge_watcher_options(watchers: &[WatchOptions]) -> Option<WatchOptions> {
    let first = watchers.first()?.clone();
    Some(watchers.iter().skip(1).fold(first, |acc, w| WatchOptions {
        accuracy: acc.accuracy.max(w.accuracy),
        interval_ms: acc.interval_ms.min(w.interval_ms),
        distance_filter_m: acc.distance_filter_m.min(w.distance_filter_m),
        background: acc.background || w.background,
    }))
}

/// Session-scoped location & geofence engine with deterministic `destroy()`.
#[derive(Default)]
pub struct LocationSession {
    destroyed: bool,
    watchers: BTreeMap<u64, WatchOptions>,
    regions: BTreeMap<String, (GeofenceRegion, bool)>,
    delivered: Vec<GeofenceEvent>,
    rearm_count: u64,
}

impl LocationSession {
    pub fn add_watcher(&mut self, id: u64, opts: WatchOptions) -> Result<(), LocationError> {
        if self.destroyed {
            return Err(LocationError::Destroyed);
        }
        self.watchers.insert(id, opts);
        Ok(())
    }

    pub fn remove_watcher(&mut self, id: u64) -> bool {
        self.watchers.remove(&id).is_some()
    }

    pub fn effective_options(&self) -> Option<WatchOptions> {
        let list: Vec<WatchOptions> = self.watchers.values().cloned().collect();
        merge_watcher_options(&list)
    }

    pub fn register_geofence(&mut self, region: GeofenceRegion) -> Result<(), LocationError> {
        if self.destroyed {
            return Err(LocationError::Destroyed);
        }
        if region.id.trim().is_empty() {
            return Err(LocationError::InvalidRegionId);
        }
        validate_coordinate(region.center)?;
        if !region.radius_m.is_finite() || region.radius_m < 10.0 || region.radius_m > 100_000.0 {
            return Err(LocationError::InvalidRadius);
        }
        self.regions.insert(region.id.clone(), (region, false));
        Ok(())
    }

    /// Evaluates a new position fix against all registered geofences and records timestamped
    /// enter/exit transitions.
    pub fn on_fix(
        &mut self,
        pos: Coordinate,
        timestamp_ms: u64,
    ) -> Result<Vec<GeofenceEvent>, LocationError> {
        if self.destroyed {
            return Err(LocationError::Destroyed);
        }
        validate_coordinate(pos)?;
        let mut fired = Vec::new();
        for (region, was_inside) in self.regions.values_mut() {
            let inside = haversine_meters(region.center, pos) <= region.radius_m;
            if inside != *was_inside {
                *was_inside = inside;
                let ev = GeofenceEvent {
                    region_id: region.id.clone(),
                    transition: if inside {
                        GeofenceTransition::Enter
                    } else {
                        GeofenceTransition::Exit
                    },
                    timestamp_ms,
                };
                self.delivered.push(ev.clone());
                fired.push(ev);
            }
        }
        Ok(fired)
    }

    /// Re-arms active geofences on Android `MY_PACKAGE_REPLACED` / `MODE_CHANGED_ACTION`.
    pub fn rearm_active_regions(&mut self) -> usize {
        if self.destroyed {
            return 0;
        }
        self.rearm_count += 1;
        self.regions.len()
    }

    pub fn delivered(&self) -> &[GeofenceEvent] {
        &self.delivered
    }

    pub fn rearm_count(&self) -> u64 {
        self.rearm_count
    }

    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.watchers.clear();
        self.regions.clear();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Merged geolocation and geofencing with shared host coordinator and multi-watcher merge."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![CoordinatorDecl {
            name: "location-manager".into(),
            policy: CoordinatorPolicy::Share,
        }],
        shapes: vec![ShapeDecl {
            name: "LocationFix".into(),
            fields: vec![
                FieldDecl {
                    name: "latitude".into(),
                    ty: TypeRef::Float {
                        min: Some(-90.0),
                        max: Some(90.0),
                    },
                    optional: false,
                    doc: "Latitude in WGS-84 degrees.".into(),
                },
                FieldDecl {
                    name: "longitude".into(),
                    ty: TypeRef::Float {
                        min: Some(-180.0),
                        max: Some(180.0),
                    },
                    optional: false,
                    doc: "Longitude in WGS-84 degrees.".into(),
                },
                FieldDecl {
                    name: "timestampMs".into(),
                    ty: TypeRef::Int {
                        min: Some(0),
                        max: None,
                    },
                    optional: false,
                    doc: "Fix timestamp in Unix milliseconds.".into(),
                },
            ],
            doc: "Geographic position fix.".into(),
        }],
        enums: vec![EnumDecl {
            name: "Accuracy".into(),
            members: vec!["coarse".into(), "balanced".into(), "high".into()],
            doc: "Requested location accuracy.".into(),
        }],
        slices: vec![
            SliceDecl {
                name: "foreground".into(),
                link_unit: "exact_pkg_location_foreground".into(),
                shared_rust_core: Some("exact-pkg-location".into()),
                host_services: vec![],
                grants: vec![GrantSpec::Capability {
                    name: "location.foreground".into(),
                }],
                contributions: vec![
                    BundleContribution::InfoPlist {
                        key: "NSLocationWhenInUseUsageDescription".into(),
                        value: "Read current location while using the app.".into(),
                    },
                    BundleContribution::AndroidPermission {
                        name: "android.permission.ACCESS_FINE_LOCATION".into(),
                    },
                ],
                required_config_keys: vec![],
                doc: "Foreground location queries and watcher streams.".into(),
            },
            SliceDecl {
                name: "geofencing".into(),
                link_unit: "exact_pkg_location_geofencing".into(),
                shared_rust_core: Some("exact-pkg-location".into()),
                host_services: vec![],
                grants: vec![GrantSpec::Capability {
                    name: "location.background".into(),
                }],
                contributions: vec![
                    BundleContribution::InfoPlist {
                        key: "NSLocationAlwaysAndWhenInUseUsageDescription".into(),
                        value: "Monitor registered geofence regions.".into(),
                    },
                    BundleContribution::AndroidPermission {
                        name: "android.permission.ACCESS_BACKGROUND_LOCATION".into(),
                    },
                ],
                required_config_keys: vec![],
                doc: "Background location and persistent geofence region monitoring.".into(),
            },
        ],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![
                Target::Ios,
                Target::Macos,
                Target::Android,
                Target::Web,
                Target::Linux,
                Target::Windows,
            ],
            targets: vec![
                TargetSupport {
                    target: Target::Ios,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("CoreLocation".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Macos,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("CoreLocation".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Android,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("FusedLocationAndGeofencing".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Web,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("GeolocationApi".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Linux,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("GeoClue2Portal".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Windows,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("WinRtGeolocator".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Tvos,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some("Continuous GPS and geofencing are unavailable on tvOS.".into()),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            OperationDecl {
                name: "getCurrentPosition".into(),
                slice: "foreground".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![],
                result: TypeRef::Named {
                    name: "LocationFix".into(),
                },
                errors: vec!["PermissionDenied".into(), "Unavailable".into()],
                resources: vec![],
                coordinators: vec!["location-manager".into()],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![GrantSpec::Capability {
                    name: "location.foreground".into(),
                }],
                requires_user_activation: false,
                requires_foreground: true,
                doc: "Read one current geographic position fix.".into(),
            },
            OperationDecl {
                name: "registerGeofence".into(),
                slice: "geofencing".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![FieldDecl {
                    name: "id".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(128),
                    },
                    optional: false,
                    doc: "Region identifier.".into(),
                }],
                result: TypeRef::Unit,
                errors: vec!["InvalidRadius".into()],
                resources: vec![ResourceKey::new(PACKAGE_ID, "geofence-table")],
                coordinators: vec!["location-manager".into()],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![GrantSpec::Capability {
                    name: "location.background".into(),
                }],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Register a persistent geofence region.".into(),
            },
        ],
        published_values: vec![],
        streams: vec![StreamDecl {
            name: "positions".into(),
            slice: "foreground".into(),
            item: TypeRef::Named {
                name: "LocationFix".into(),
            },
            contract: StreamContract::LatestValue { window_ms: 250 },
            grants: vec![GrantSpec::Capability {
                name: "location.foreground".into(),
            }],
            doc: "Coalesced position watch stream.".into(),
        }],
        views: vec![],
        activation_roots: vec![],
    }
}

#[derive(Clone, Default)]
pub struct LocationReducer;

impl L1Reducer for LocationReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({}),
            durable: json!({ "geofences": [] }),
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let mut next = state.clone();
        match input {
            ReducerInput::Call {
                request_id,
                operation,
                ..
            } if operation == "getCurrentPosition" => (
                next,
                vec![ReducerEffect::Reply {
                    request_id: *request_id,
                    result: Ok(json!({
                        "latitude": 37.4419,
                        "longitude": -122.1430,
                        "timestampMs": env.now_ms,
                    })),
                }],
            ),
            ReducerInput::Call {
                request_id,
                operation,
                args,
            } if operation == "registerGeofence" => {
                if let Some(arr) = next.durable["geofences"].as_array_mut() {
                    if let Some(id) = args.get("id") {
                        arr.push(id.clone());
                    }
                }
                (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(Json::Null),
                    }],
                )
            }
            _ => (next, vec![]),
        }
    }
}
