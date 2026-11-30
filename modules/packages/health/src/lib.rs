//! `@exact/health`: Read and write vitals (heart rate, HRV), sleep, body metrics,
//! nutrition, and workouts+routes with anchored incremental sync, Unix-epoch clock
//! validation (closing Android monotonic-clock bugs), validated unit parsing (closing
//! uncatchable `HKUnit` ObjC exceptions), and safe `after: None` pagination
//! (LLP 1172.008.000 §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const PACKAGE_ID: &str = "@exact/health";
/// Minimum realistic Unix epoch ms (2000-01-01T00:00:00Z) catching uptime monotonic clocks.
pub const MIN_WALL_EPOCH_MS: i64 = 946_684_800_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HealthRecordKind {
    HeartRateBpm,
    HrvSdnnMs,
    SleepStage,
    BodyMassKg,
    DietaryEnergyKcal,
    WorkoutWithRoute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HealthUnit {
    CountPerMin,
    Millisecond,
    Kilogram,
    Kilocalorie,
    Meter,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HealthSample {
    pub id: String,
    pub kind: HealthRecordKind,
    pub value: f64,
    pub unit: HealthUnit,
    pub start_epoch_ms: i64,
    pub end_epoch_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HealthError {
    Destroyed,
    MonotonicClockRefused(i64),
    InvalidTimeRange {
        start: i64,
        end: i64,
    },
    IncompatibleUnit {
        kind: HealthRecordKind,
        unit: HealthUnit,
    },
    NonFiniteValue,
}

/// Validates unit-to-record compatibility BEFORE touching HealthKit `HKUnit` (preventing
/// uncatchable ObjC NSInvalidArgumentException crashes) and enforces wall-clock Unix epoch.
pub fn validate_sample(sample: &HealthSample) -> Result<(), HealthError> {
    if !sample.value.is_finite() || sample.value < 0.0 {
        return Err(HealthError::NonFiniteValue);
    }
    if sample.start_epoch_ms < MIN_WALL_EPOCH_MS {
        return Err(HealthError::MonotonicClockRefused(sample.start_epoch_ms));
    }
    if sample.end_epoch_ms < sample.start_epoch_ms {
        return Err(HealthError::InvalidTimeRange {
            start: sample.start_epoch_ms,
            end: sample.end_epoch_ms,
        });
    }
    let unit_ok = matches!(
        (sample.kind, sample.unit),
        (HealthRecordKind::HeartRateBpm, HealthUnit::CountPerMin)
            | (HealthRecordKind::HrvSdnnMs, HealthUnit::Millisecond)
            | (HealthRecordKind::SleepStage, HealthUnit::Millisecond)
            | (HealthRecordKind::BodyMassKg, HealthUnit::Kilogram)
            | (HealthRecordKind::DietaryEnergyKcal, HealthUnit::Kilocalorie)
            | (HealthRecordKind::WorkoutWithRoute, HealthUnit::Meter)
    );
    if !unit_ok {
        return Err(HealthError::IncompatibleUnit {
            kind: sample.kind,
            unit: sample.unit,
        });
    }
    Ok(())
}

/// Anchored incremental health store supporting `after: None` and batch pagination without N+1 IPC.
#[derive(Default)]
pub struct HealthAnchorStore {
    destroyed: bool,
    log: Vec<(u64, HealthSample)>,
    next_anchor: u64,
}

impl HealthAnchorStore {
    pub fn write_sample(&mut self, sample: HealthSample) -> Result<u64, HealthError> {
        if self.destroyed {
            return Err(HealthError::Destroyed);
        }
        validate_sample(&sample)?;
        self.next_anchor += 1;
        let anchor = self.next_anchor;
        self.log.push((anchor, sample));
        Ok(anchor)
    }

    /// Queries samples strictly after `after_anchor` (accepting `None` cleanly for initial sync).
    pub fn query_anchored(
        &self,
        after_anchor: Option<u64>,
        limit: usize,
    ) -> Result<(Vec<HealthSample>, u64), HealthError> {
        if self.destroyed {
            return Err(HealthError::Destroyed);
        }
        let floor = after_anchor.unwrap_or(0);
        let mut out = Vec::new();
        let mut max_anchor = floor;
        for (a, s) in &self.log {
            if *a > floor {
                out.push(s.clone());
                max_anchor = (*a).max(max_anchor);
                if out.len() >= limit.max(1) {
                    break;
                }
            }
        }
        Ok((out, max_anchor))
    }

    pub fn destroy(&mut self) {
        self.destroyed = true;
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Anchored read/write HealthKit and Health Connect vitals, sleep, nutrition, and workouts."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![ShapeDecl {
            name: "AnchoredPage".into(),
            fields: vec![FieldDecl {
                name: "nextAnchor".into(),
                ty: TypeRef::Int {
                    min: Some(0),
                    max: None,
                },
                optional: false,
                doc: "Monotonic incremental sync anchor.".into(),
            }],
            doc: "Anchored incremental health sync page.".into(),
        }],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "core".into(),
            link_unit: "exact_pkg_health_core".into(),
            shared_rust_core: Some("exact-pkg-health".into()),
            host_services: vec![],
            grants: vec![GrantSpec::Capability {
                name: "health.read".into(),
            }],
            contributions: vec![
                BundleContribution::Entitlement {
                    key: "com.apple.developer.healthkit".into(),
                    value: "true".into(),
                    privileged: false,
                },
                BundleContribution::InfoPlist {
                    key: "NSHealthShareUsageDescription".into(),
                    value: "Read authorized health records.".into(),
                },
            ],
            required_config_keys: vec![],
            doc: "Anchored health records read/write slice.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Android],
            targets: vec![
                supported(Target::Ios, "HealthKit"),
                supported(Target::Android, "AndroidHealthConnect"),
                refused(Target::Macos, "HealthKit is unavailable on macOS."),
                refused(Target::Tvos, "HealthKit is unavailable on tvOS."),
                refused(Target::Web, "No standard Web health store API."),
                refused(Target::Linux, "No OS health store on Linux."),
                refused(Target::Windows, "No OS health store on Windows."),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "queryAnchored".into(),
            slice: "core".into(),
            affinity: ExecutionAffinity::Pool,
            sync_from_owner: false,
            args: vec![FieldDecl {
                name: "after".into(),
                ty: TypeRef::Option {
                    inner: Box::new(TypeRef::Int {
                        min: Some(0),
                        max: None,
                    }),
                },
                optional: true,
                doc: "Optional previous sync anchor (null for initial sync).".into(),
            }],
            result: TypeRef::Named {
                name: "AnchoredPage".into(),
            },
            errors: vec!["PermissionDenied".into()],
            resources: vec![],
            coordinators: vec![],
            contention: ContentionPolicy::Queue,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![GrantSpec::Capability {
                name: "health.read".into(),
            }],
            requires_user_activation: false,
            requires_foreground: false,
            doc: "Fetch incremental health samples after an optional anchor.".into(),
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
        receipt_class: ReceiptClass::Attended,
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
        receipt_class: ReceiptClass::Attended,
    }
}

#[derive(Clone, Default)]
pub struct HealthReducer;

impl L1Reducer for HealthReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({}),
            durable: json!({ "anchor": 0 }),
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
            if operation == "queryAnchored" {
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!({ "nextAnchor": state.durable["anchor"] })),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
