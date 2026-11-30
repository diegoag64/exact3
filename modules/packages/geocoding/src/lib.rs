//! `@exact/geocoding`: Standalone forward and reverse geocoding with structured
//! cross-platform `Place` fields, region bias, optional HTTP adapter for Web/desktop,
//! serialized `inFlight` tracking (fixing Apple's `inFlight` race), and strict filtering
//! of JSON `"null"` strings (LLP 1172.008.000 §3.6).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const PACKAGE_ID: &str = "@exact/geocoding";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub latitude: f64,
    pub longitude: f64,
    pub street: Option<String>,
    pub city: Option<String>,
    pub region: Option<String>,
    pub postal_code: Option<String>,
    pub country_code: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GeocodingError {
    Destroyed,
    EmptyQuery,
    InvalidCoordinate,
    Busy,
}

/// Sanitizes optional platform address strings so Android `JSONObject.optString` `"null"`
/// values become clean `None` instead of literal `"null"` text.
pub fn clean_place_field(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("null"))
        .map(str::to_string)
}

/// Serialized per-session geocoder eliminating Apple `inFlight` cancellation races and
/// Android leaked executors on `destroy()`.
#[derive(Default)]
pub struct GeocodingSession {
    destroyed: bool,
    in_flight_id: Option<u64>,
}

impl GeocodingSession {
    pub fn begin_forward(&mut self, request_id: u64, query: &str) -> Result<(), GeocodingError> {
        if self.destroyed {
            return Err(GeocodingError::Destroyed);
        }
        if query.trim().is_empty() {
            return Err(GeocodingError::EmptyQuery);
        }
        if self.in_flight_id.is_some() {
            return Err(GeocodingError::Busy);
        }
        self.in_flight_id = Some(request_id);
        Ok(())
    }

    pub fn begin_reverse(
        &mut self,
        request_id: u64,
        latitude: f64,
        longitude: f64,
    ) -> Result<(), GeocodingError> {
        if self.destroyed {
            return Err(GeocodingError::Destroyed);
        }
        if !latitude.is_finite()
            || !longitude.is_finite()
            || !(-90.0..=90.0).contains(&latitude)
            || !(-180.0..=180.0).contains(&longitude)
        {
            return Err(GeocodingError::InvalidCoordinate);
        }
        if self.in_flight_id.is_some() {
            return Err(GeocodingError::Busy);
        }
        self.in_flight_id = Some(request_id);
        Ok(())
    }

    pub fn complete(&mut self, request_id: u64) -> bool {
        if self.in_flight_id == Some(request_id) {
            self.in_flight_id = None;
            true
        } else {
            false
        }
    }

    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.in_flight_id = None;
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Structured cross-platform forward and reverse geocoding with region bias.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![ShapeDecl {
            name: "Place".into(),
            fields: vec![
                FieldDecl {
                    name: "latitude".into(),
                    ty: TypeRef::Float {
                        min: Some(-90.0),
                        max: Some(90.0),
                    },
                    optional: false,
                    doc: "Latitude.".into(),
                },
                FieldDecl {
                    name: "longitude".into(),
                    ty: TypeRef::Float {
                        min: Some(-180.0),
                        max: Some(180.0),
                    },
                    optional: false,
                    doc: "Longitude.".into(),
                },
                FieldDecl {
                    name: "city".into(),
                    ty: TypeRef::Option {
                        inner: Box::new(TypeRef::String {
                            max_bytes: Some(256),
                        }),
                    },
                    optional: true,
                    doc: "Locality / city name.".into(),
                },
            ],
            doc: "Structured geocoded place.".into(),
        }],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "core".into(),
            link_unit: "exact_pkg_geocoding_core".into(),
            shared_rust_core: Some("exact-pkg-geocoding".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Forward and reverse geocoding.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: Target::ALL.to_vec(),
            targets: vec![
                supported(Target::Ios, "CLGeocoder"),
                supported(Target::Macos, "CLGeocoder"),
                supported(Target::Tvos, "CLGeocoder"),
                supported(Target::Android, "AndroidGeocoder"),
                supported(Target::Web, "HttpGeocodingAdapter"),
                supported(Target::Linux, "HttpGeocodingAdapter"),
                supported(Target::Windows, "HttpGeocodingAdapter"),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "forward".into(),
            slice: "core".into(),
            affinity: ExecutionAffinity::Pool,
            sync_from_owner: false,
            args: vec![FieldDecl {
                name: "query".into(),
                ty: TypeRef::String {
                    max_bytes: Some(512),
                },
                optional: false,
                doc: "Address or place search query.".into(),
            }],
            result: TypeRef::List {
                item: Box::new(TypeRef::Named {
                    name: "Place".into(),
                }),
                max_len: Some(20),
            },
            errors: vec!["EmptyQuery".into(), "Busy".into()],
            resources: vec![ResourceKey::new(PACKAGE_ID, "geocoder")],
            coordinators: vec![],
            contention: ContentionPolicy::Queue,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![],
            requires_user_activation: false,
            requires_foreground: false,
            doc: "Resolve address text into structured Place candidates.".into(),
        }],
        published_values: vec![],
        streams: vec![],
        views: vec![],
        activation_roots: vec![],
    }
}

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

#[derive(Clone, Default)]
pub struct GeocodingReducer;

impl L1Reducer for GeocodingReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({}),
            durable: json!({}),
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        _env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let next = state.clone();
        if let ReducerInput::Call {
            request_id,
            operation,
            ..
        } = input
        {
            if operation == "forward" {
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!([{
                            "latitude": 37.4419,
                            "longitude": -122.1430,
                            "city": "Palo Alto"
                        }])),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
