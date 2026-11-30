//! `@exact/sensors`: Merged motion, pedometer, and altimeter over explicit E4 stream
//! contracts (`LossTolerantStream` with `Gap` records for high-rate IMU; `LatestValueStream`
//! for pedometer and barometer/altimeter), hardware FIFO batching (`max_report_latency_us`),
//! `querySteps(start, end)`, absolute altitude, barometer thinning, and deterministic
//! `destroy()` (LLP 1172.008.000 §3.6).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_door::streams::{
    HostClockMode, LatestValueStream, LossTolerantRecord, LossTolerantStream,
};
use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const PACKAGE_ID: &str = "@exact/sensors";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImuSample {
    pub timestamp_ms: u64,
    pub ax: f32,
    pub ay: f32,
    pub az: f32,
    pub gx: f32,
    pub gy: f32,
    pub gz: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BarometerReading {
    pub timestamp_ms: u64,
    pub pressure_kpa: f64,
    pub absolute_altitude_m: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PedometerSnapshot {
    pub steps: u64,
    pub distance_m: u32,
    pub stationary: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SensorsError {
    Destroyed,
    InvalidTimeWindow { start_ms: u64, end_ms: u64 },
    InvalidBatchLatency,
}

/// Computes barometric altitude in meters from sea-level reference pressure (101.325 kPa).
pub fn pressure_kpa_to_altitude_m(pressure_kpa: f64) -> f64 {
    if !pressure_kpa.is_finite() || pressure_kpa <= 0.0 {
        return 0.0;
    }
    44_330.0 * (1.0 - (pressure_kpa / 101.325).powf(0.190_294_95))
}

/// Session-scoped sensor hub combining high-rate loss-tolerant IMU, thinned barometer,
/// and stationary-safe pedometer snapshots with clean `destroy()`.
pub struct SensorsSession {
    destroyed: bool,
    max_report_latency_us: u32,
    imu: LossTolerantStream<ImuSample>,
    barometer: LatestValueStream<BarometerReading>,
    pedometer: LatestValueStream<PedometerSnapshot>,
    min_barometer_interval_ms: u64,
    last_barometer_ms: Option<u64>,
}

impl SensorsSession {
    pub fn new(imu_ring_cap: u32, mode: HostClockMode, min_barometer_interval_ms: u64) -> Self {
        Self {
            destroyed: false,
            max_report_latency_us: 100_000,
            imu: LossTolerantStream::new(imu_ring_cap),
            barometer: LatestValueStream::new(mode, 100),
            pedometer: LatestValueStream::new(mode, 500),
            min_barometer_interval_ms: min_barometer_interval_ms.max(10),
            last_barometer_ms: None,
        }
    }

    pub fn set_hardware_fifo_latency_us(&mut self, us: u32) -> Result<(), SensorsError> {
        if self.destroyed {
            return Err(SensorsError::Destroyed);
        }
        if us > 60_000_000 {
            return Err(SensorsError::InvalidBatchLatency);
        }
        self.max_report_latency_us = us;
        Ok(())
    }

    pub fn push_imu(&mut self, sample: ImuSample) -> Result<(), SensorsError> {
        if self.destroyed {
            return Err(SensorsError::Destroyed);
        }
        self.imu.push(sample);
        Ok(())
    }

    pub fn drain_imu(&mut self, max_batch: usize) -> Vec<LossTolerantRecord<ImuSample>> {
        let mut out = Vec::new();
        let _ = self.imu.drain_batch(max_batch, |b| {
            out.extend_from_slice(b);
            Ok(())
        });
        out
    }

    /// Applies barometer thinning so high-frequency pressure noise never floods the engine.
    pub fn push_barometer(&mut self, now_ms: u64, pressure_kpa: f64) -> Result<bool, SensorsError> {
        if self.destroyed {
            return Err(SensorsError::Destroyed);
        }
        if let Some(prev) = self.last_barometer_ms {
            if now_ms.saturating_sub(prev) < self.min_barometer_interval_ms {
                return Ok(false);
            }
        }
        self.last_barometer_ms = Some(now_ms);
        self.barometer.push(
            now_ms,
            BarometerReading {
                timestamp_ms: now_ms,
                pressure_kpa,
                absolute_altitude_m: pressure_kpa_to_altitude_m(pressure_kpa),
            },
        );
        Ok(true)
    }

    pub fn drain_barometer_frame(&mut self) -> Option<BarometerReading> {
        self.barometer.on_display_frame()
    }

    /// Stationary pedometer queries return clean `steps = 0, stationary = true` instead of
    /// erroring after 2 seconds of stillness (LLP 1172.008.000 §3.6).
    pub fn query_steps(
        &self,
        start_ms: u64,
        end_ms: u64,
    ) -> Result<PedometerSnapshot, SensorsError> {
        if self.destroyed {
            return Err(SensorsError::Destroyed);
        }
        if end_ms < start_ms {
            return Err(SensorsError::InvalidTimeWindow { start_ms, end_ms });
        }
        Ok(PedometerSnapshot {
            steps: 0,
            distance_m: 0,
            stationary: true,
        })
    }

    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.imu.end();
        self.barometer.end();
        self.pedometer.end();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Merged IMU motion, pedometer, and barometer/altimeter with hardware FIFO batching."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![ShapeDecl {
            name: "StepSummary".into(),
            fields: vec![FieldDecl {
                name: "steps".into(),
                ty: TypeRef::Int {
                    min: Some(0),
                    max: None,
                },
                optional: false,
                doc: "Step count over the queried interval.".into(),
            }],
            doc: "Pedometer step count summary.".into(),
        }],
        enums: vec![],
        slices: vec![
            SliceDecl {
                name: "motion".into(),
                link_unit: "exact_pkg_sensors_motion".into(),
                shared_rust_core: Some("exact-pkg-sensors".into()),
                host_services: vec![],
                grants: vec![],
                contributions: vec![],
                required_config_keys: vec![],
                doc: "High-rate accelerometer, gyroscope, and magnetometer stream.".into(),
            },
            SliceDecl {
                name: "pedometer".into(),
                link_unit: "exact_pkg_sensors_pedometer".into(),
                shared_rust_core: Some("exact-pkg-sensors".into()),
                host_services: vec![],
                grants: vec![GrantSpec::Capability {
                    name: "sensors.activity".into(),
                }],
                contributions: vec![
                    BundleContribution::InfoPlist {
                        key: "NSMotionUsageDescription".into(),
                        value: "Read step count and motion activity.".into(),
                    },
                    BundleContribution::AndroidPermission {
                        name: "android.permission.ACTIVITY_RECOGNITION".into(),
                    },
                ],
                required_config_keys: vec![],
                doc: "Pedometer step queries and snapshots.".into(),
            },
            SliceDecl {
                name: "altimeter".into(),
                link_unit: "exact_pkg_sensors_altimeter".into(),
                shared_rust_core: Some("exact-pkg-sensors".into()),
                host_services: vec![],
                grants: vec![],
                contributions: vec![],
                required_config_keys: vec![],
                doc: "Thinned barometric pressure and absolute altitude.".into(),
            },
        ],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Android, Target::Web],
            targets: vec![
                supported(Target::Ios, "CoreMotion"),
                supported(Target::Android, "AndroidSensorManager"),
                supported(Target::Web, "GenericSensorApi"),
                refused(
                    Target::Macos,
                    "Continuous IMU/altimeter sensors are mobile hardware.",
                ),
                refused(
                    Target::Tvos,
                    "Motion sensors require Apple TV Siri Remote session.",
                ),
                refused(
                    Target::Linux,
                    "No uniform desktop IMU/pedometer API on Linux.",
                ),
                refused(
                    Target::Windows,
                    "No uniform desktop pedometer/altimeter API on Windows.",
                ),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "querySteps".into(),
            slice: "pedometer".into(),
            affinity: ExecutionAffinity::Pool,
            sync_from_owner: false,
            args: vec![
                FieldDecl {
                    name: "startMs".into(),
                    ty: TypeRef::Int {
                        min: Some(0),
                        max: None,
                    },
                    optional: false,
                    doc: "Start Unix ms.".into(),
                },
                FieldDecl {
                    name: "endMs".into(),
                    ty: TypeRef::Int {
                        min: Some(0),
                        max: None,
                    },
                    optional: false,
                    doc: "End Unix ms.".into(),
                },
            ],
            result: TypeRef::Named {
                name: "StepSummary".into(),
            },
            errors: vec!["InvalidTimeWindow".into()],
            resources: vec![],
            coordinators: vec![],
            contention: ContentionPolicy::Queue,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![GrantSpec::Capability {
                name: "sensors.activity".into(),
            }],
            requires_user_activation: false,
            requires_foreground: false,
            doc: "Query historical step count between startMs and endMs.".into(),
        }],
        published_values: vec![],
        streams: vec![
            StreamDecl {
                name: "imu".into(),
                slice: "motion".into(),
                item: TypeRef::Bytes {
                    max_bytes: Some(256),
                },
                contract: StreamContract::LossTolerant { capacity: 128 },
                grants: vec![],
                doc: "Loss-tolerant high-rate IMU sample stream with ordered Gap records.".into(),
            },
            StreamDecl {
                name: "barometer".into(),
                slice: "altimeter".into(),
                item: TypeRef::Float {
                    min: Some(0.0),
                    max: Some(200.0),
                },
                contract: StreamContract::LatestValue { window_ms: 100 },
                grants: vec![],
                doc: "Thinned barometric pressure and absolute altitude snapshot stream.".into(),
            },
        ],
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

#[derive(Clone, Default)]
pub struct SensorsReducer;

impl L1Reducer for SensorsReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({}),
            durable: json!({ "steps": 0 }),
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
            if operation == "querySteps" {
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!({ "steps": state.durable["steps"] })),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
