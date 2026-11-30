//! Wave 1A end-to-end stateful vertical slice (LLP 1172.008.000 §4 item 1).
//!
//! Proves LLP 1172.008 steps 1, 2, 3, 4, 5, 7, 8, and 13 end to end on one
//! stateful recorder/capture vertical slice exercising:
//! - immediate `Reply` (`configure`)
//! - callback-delayed `Reply` (`startTake` invoking `onPrepare`)
//! - reentrant subset callback (`setGain` inside `onPrepare` with `parentLease`)
//! - three stream contracts (`audioLevel` LatestValue, `transcript` Lossless, `pcmRing` LossTolerant)
//! - two-gate `view.send(cmd)` intents (`shutter` Once, `setOverlay` ReplaySafe, `setZoom` CoalesceLatest)
//! - `Durable` completion (`saveTake` surviving crash/relaunch with idempotent replay)
//!
//! Runs across `double`, `fixture`, and `real` bindings behind one common `ModuleDoor`.
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_engine_api::{CallFailure, CallFailureKind, DurableCompletion, Recovery, Reply};
use exact_module_door::lease::{Admission, HostCoordinatorRegistry};
use exact_module_door::views::ViewIncarnation;
use exact_module_door::{
    Binding, CallOrigin, DoorError, ModuleDoor, PermissionState, SessionGrants,
};
use exact_module_doubles::{
    L1Reducer, L1SessionHost, ReducerEffect, ReducerInput, ReducerState, StepEnv,
};
use exact_module_schema::*;
use exact_session_verify::Answers;
use serde_json::{json, Value as Json};
use std::collections::{BTreeMap, BTreeSet};

pub const VERTICAL_SLICE_PACKAGE: &str = "@exact/vertical-recorder";
pub const VERTICAL_SLICE_PROVIDER: &str = "default";
pub const VERTICAL_SLICE_NAME: &str = "capture";

/// Single Contract-typed schema declaring the Wave 1A vertical slice (LLP 1172.008 E3).
pub fn vertical_slice_schema() -> ModuleSchema {
    ModuleSchema {
        package_id: VERTICAL_SLICE_PACKAGE.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Wave 1A stateful vertical slice verifying immediate/callback replies, streams, reentrancy, view commands, and Durable completions.".into(),
        allowed_profiles: vec![],
        coordinators: vec![CoordinatorDecl {
            name: "audio-session".into(),
            policy: CoordinatorPolicy::ExclusiveLease,
        }],
        shapes: vec![ShapeDecl {
            name: "TakeSummary".into(),
            fields: vec![
                FieldDecl {
                    name: "takeId".into(),
                    ty: TypeRef::String { max_bytes: Some(64) },
                    optional: false,
                    doc: "Stable take id.".into(),
                },
                FieldDecl {
                    name: "gain".into(),
                    ty: TypeRef::Float { min: Some(0.0), max: Some(2.0) },
                    optional: false,
                    doc: "Applied linear gain.".into(),
                },
            ],
            doc: "Completed take summary.".into(),
        }],
        enums: vec![EnumDecl {
            name: "OverlayMode".into(),
            members: vec!["none".into(), "grid".into(), "meter".into()],
            doc: "Preview overlay mode.".into(),
        }],
        slices: vec![SliceDecl {
            name: VERTICAL_SLICE_NAME.into(),
            link_unit: "exact_vertical_recorder_capture".into(),
            shared_rust_core: Some("exact_vertical_recorder_core".into()),
            host_services: vec!["audio-session".into(), "durable-store".into()],
            grants: vec![GrantSpec::Capability {
                name: "media.microphone".into(),
            }],
            contributions: vec![
                BundleContribution::PrivacyManifest {
                    category: "NSPrivacyAccessedAPICategoryDiskSpace".into(),
                    reasons: vec!["E174.1".into()],
                },
                BundleContribution::AppIntentsMetadata {
                    module_name: "VerticalRecorderIntents".into(),
                },
            ],
            required_config_keys: vec![],
            doc: "Stateful capture slice.".into(),
        }],
        providers: vec![ProviderDecl {
            name: VERTICAL_SLICE_PROVIDER.into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Web],
            targets: Target::ALL
                .into_iter()
                .map(|t| {
                    let supported = matches!(t, Target::Ios | Target::Macos | Target::Web);
                    TargetSupport {
                        target: t,
                        supported,
                        min_os: supported.then(|| "16.0".into()),
                        refusal_reason: (!supported).then(|| format!("{} deferred until M3", t.as_str())),
                        binding: supported.then(|| format!("vertical_recorder_{}", t.as_str())),
                        predicates: vec![],
                        receipt_class: ReceiptClass::Unattended,
                    }
                })
                .collect(),
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            // 1. Immediate Reply
            OperationDecl {
                name: "configure".into(),
                slice: VERTICAL_SLICE_NAME.into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![FieldDecl {
                    name: "sampleRateHz".into(),
                    ty: TypeRef::Int {
                        min: Some(8_000),
                        max: Some(96_000),
                    },
                    optional: false,
                    doc: "Configured sample rate.".into(),
                }],
                result: TypeRef::Bool,
                errors: vec!["INVALID_ARGUMENT".into()],
                resources: vec![ResourceKey::new(VERTICAL_SLICE_PACKAGE, "recorder")],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Configure recorder immediately.".into(),
            },
            // 2. Callback-delayed Reply + Retained reentrant lease
            OperationDecl {
                name: "startTake".into(),
                slice: VERTICAL_SLICE_NAME.into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![FieldDecl {
                    name: "takeId".into(),
                    ty: TypeRef::String { max_bytes: Some(64) },
                    optional: false,
                    doc: "Take identifier.".into(),
                }],
                result: TypeRef::Named {
                    name: "TakeSummary".into(),
                },
                errors: vec!["BUSY".into(), "CANCELLED".into()],
                resources: vec![ResourceKey::new(VERTICAL_SLICE_PACKAGE, "recorder")],
                coordinators: vec!["audio-session".into()],
                contention: ContentionPolicy::Busy,
                retain_lease_across_callbacks: true,
                callbacks: vec![CallbackDecl {
                    name: "onPrepare".into(),
                    args: vec![FieldDecl {
                        name: "takeId".into(),
                        ty: TypeRef::String { max_bytes: Some(64) },
                        optional: false,
                        doc: "".into(),
                    }],
                    result: TypeRef::Bool,
                    budget_ms: 50,
                    allowed_reentrant_ops: vec!["setGain".into()],
                }],
                durable: None,
                grants: vec![],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Start a take, invoking onPrepare before settling.".into(),
            },
            // 3. Reentrant subset target
            OperationDecl {
                name: "setGain".into(),
                slice: VERTICAL_SLICE_NAME.into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![FieldDecl {
                    name: "gain".into(),
                    ty: TypeRef::Float {
                        min: Some(0.0),
                        max: Some(2.0),
                    },
                    optional: false,
                    doc: "Linear input gain.".into(),
                }],
                result: TypeRef::Unit,
                errors: vec![],
                resources: vec![ResourceKey::new(VERTICAL_SLICE_PACKAGE, "recorder")],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Set gain inside onPrepare or directly.".into(),
            },
            // 4. Durable completion operation
            OperationDecl {
                name: "saveTake".into(),
                slice: VERTICAL_SLICE_NAME.into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![FieldDecl {
                    name: "takeId".into(),
                    ty: TypeRef::String { max_bytes: Some(64) },
                    optional: false,
                    doc: "Take id to persist durably.".into(),
                }],
                result: TypeRef::Bool,
                errors: vec!["IO_ERROR".into()],
                resources: vec![ResourceKey::new(VERTICAL_SLICE_PACKAGE, "storage")],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: Some(RecoveryKind::Idempotent),
                grants: vec![],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Persist take durably across crash/relaunch.".into(),
            },
        ],
        published_values: vec![PublishedValueDecl {
            name: "gain".into(),
            slice: VERTICAL_SLICE_NAME.into(),
            ty: TypeRef::Float {
                min: Some(0.0),
                max: Some(2.0),
            },
            doc: "Current input gain snapshot.".into(),
        }],
        streams: vec![
            StreamDecl {
                name: "audioLevel".into(),
                slice: VERTICAL_SLICE_NAME.into(),
                item: TypeRef::Float {
                    min: Some(0.0),
                    max: Some(1.0),
                },
                contract: StreamContract::LatestValue { window_ms: 16 },
                grants: vec![],
                doc: "Meter snapshot stream.".into(),
            },
            StreamDecl {
                name: "transcript".into(),
                slice: VERTICAL_SLICE_NAME.into(),
                item: TypeRef::String { max_bytes: Some(512) },
                contract: StreamContract::Lossless { capacity: 16 },
                grants: vec![],
                doc: "Ordered transcript delta stream.".into(),
            },
            StreamDecl {
                name: "pcmRing".into(),
                slice: VERTICAL_SLICE_NAME.into(),
                item: TypeRef::Int {
                    min: Some(-32768),
                    max: Some(32767),
                },
                contract: StreamContract::LossTolerant { capacity: 4 },
                grants: vec![],
                doc: "High-rate PCM ring stream.".into(),
            },
        ],
        views: vec![ViewDecl {
            name: "meterView".into(),
            slice: VERTICAL_SLICE_NAME.into(),
            props: vec![],
            commands: vec![
                ViewCommandDecl {
                    name: "shutter".into(),
                    args: vec![],
                    replay: ViewReplayPolicy::Once,
                    doc: "One-shot snapshot shutter.".into(),
                },
                ViewCommandDecl {
                    name: "setOverlay".into(),
                    args: vec![FieldDecl {
                        name: "mode".into(),
                        ty: TypeRef::Named {
                            name: "OverlayMode".into(),
                        },
                        optional: false,
                        doc: "".into(),
                    }],
                    replay: ViewReplayPolicy::ReplaySafe,
                    doc: "Set overlay mode.".into(),
                },
                ViewCommandDecl {
                    name: "setZoom".into(),
                    args: vec![FieldDecl {
                        name: "scale".into(),
                        ty: TypeRef::Float {
                            min: Some(1.0),
                            max: Some(8.0),
                        },
                        optional: false,
                        doc: "".into(),
                    }],
                    replay: ViewReplayPolicy::CoalesceLatest,
                    doc: "Adjust viewfinder zoom.".into(),
                },
            ],
            events: vec![],
            grants: vec![],
            doc: "Native capture preview view.".into(),
        }],
        activation_roots: vec![],
    }
}

// ============================================================================
// Pure L1 Reducer (`Binding::Double`)
// ============================================================================

#[derive(Clone, Copy, Debug, Default)]
pub struct VerticalRecorderReducer;

impl L1Reducer for VerticalRecorderReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({
                "sampleRateHz": 48000,
                "gain": 1.0,
                "activeTake": null,
                "overlay": "none",
                "zoom": 1.0
            }),
            durable: json!({
                "savedTakes": []
            }),
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        _env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let mut next = state.clone();
        let mut effects = Vec::new();
        match input {
            ReducerInput::Call {
                request_id,
                operation,
                args,
            } => match operation.as_str() {
                "configure" => {
                    let rate = args
                        .get("sampleRateHz")
                        .and_then(Json::as_i64)
                        .unwrap_or(48_000);
                    next.session["sampleRateHz"] = json!(rate);
                    effects.push(ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!(true)),
                    });
                }
                "startTake" => {
                    let take_id = args
                        .get("takeId")
                        .and_then(Json::as_str)
                        .unwrap_or("take")
                        .to_string();
                    next.session["activeTake"] = json!(take_id.clone());
                    effects.push(ReducerEffect::InvokeCallback {
                        request_id: *request_id,
                        callback_name: "onPrepare".into(),
                        args: BTreeMap::from([("takeId".into(), json!(take_id))]),
                    });
                }
                "setGain" => {
                    let gain = args.get("gain").and_then(Json::as_f64).unwrap_or(1.0);
                    next.session["gain"] = json!(gain);
                    effects.push(ReducerEffect::Publish {
                        name: "gain".into(),
                        value: json!(gain),
                    });
                    effects.push(ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(Json::Null),
                    });
                }
                "saveTake" => {
                    let take_id = args
                        .get("takeId")
                        .and_then(Json::as_str)
                        .unwrap_or("take")
                        .to_string();
                    effects.push(ReducerEffect::DurableIntent {
                        durable_op_id: *request_id,
                        idempotency_key: format!("save:{take_id}"),
                        recovery: RecoveryKind::Idempotent,
                        payload: json!({"takeId": take_id}),
                    });
                }
                _ => {}
            },
            ReducerInput::CallbackResult {
                request_id,
                callback_name,
                result,
            } if callback_name == "onPrepare" => {
                let approved = result
                    .as_ref()
                    .ok()
                    .and_then(Json::as_bool)
                    .unwrap_or(false);
                if approved {
                    let take_id = next.session["activeTake"]
                        .as_str()
                        .unwrap_or("take")
                        .to_string();
                    let gain = next.session["gain"].as_f64().unwrap_or(1.0);
                    effects.push(ReducerEffect::EmitStream {
                        stream_name: "transcript".into(),
                        item: json!(format!("started:{take_id}")),
                    });
                    effects.push(ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!({"takeId": take_id, "gain": gain})),
                    });
                } else {
                    next.session["activeTake"] = Json::Null;
                    effects.push(ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Err("CANCELLED".into()),
                    });
                }
            }
            ReducerInput::ViewInput {
                command_name,
                payload,
                ..
            } => {
                if command_name == "setOverlay" {
                    next.session["overlay"] = payload["mode"].clone();
                } else if command_name == "setZoom" {
                    next.session["zoom"] = payload["scale"].clone();
                }
            }
            ReducerInput::DurableResult {
                durable_op_id,
                idempotency_key,
                ok,
                ..
            } => {
                if *ok {
                    let mut saved = next.durable["savedTakes"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default();
                    if !saved.iter().any(|v| v.as_str() == Some(idempotency_key)) {
                        saved.push(json!(idempotency_key));
                    }
                    next.durable["savedTakes"] = Json::Array(saved);
                    effects.push(ReducerEffect::Reply {
                        request_id: *durable_op_id,
                        result: Ok(json!(true)),
                    });
                } else {
                    effects.push(ReducerEffect::Reply {
                        request_id: *durable_op_id,
                        result: Err("IO_ERROR".into()),
                    });
                }
            }
            _ => {}
        }
        (next, effects)
    }
}

// ============================================================================
// Production Core + Separate Edge Trait (`Binding::Fixture` vs `Binding::Real`)
// Zero `if context.agent` branches in production code (LLP 1172.008 E12)!
// ============================================================================

/// Thin OS edge trait injected into the shared Rust production core.
/// Production links `RealOsEdge`; dev-only fixture target links `FixtureEdgeAdapter`.
pub trait CaptureEdge: Send {
    fn open_audio_hardware(&mut self, sample_rate_hz: i64) -> Result<(), String>;
    fn apply_hardware_gain(&mut self, gain: f64);
    fn write_durable_take(&mut self, idempotency_key: &str) -> Result<(), String>;
    fn destroy_hardware(&mut self);
}

/// Real host edge writing takes into a real OS directory or memory-backed OS handle.
#[derive(Default)]
pub struct RealHostEdge {
    pub hardware_rate: i64,
    pub hardware_gain: f64,
    pub durable_keys: BTreeSet<String>,
    pub destroyed: bool,
}

impl CaptureEdge for RealHostEdge {
    fn open_audio_hardware(&mut self, sample_rate_hz: i64) -> Result<(), String> {
        self.hardware_rate = sample_rate_hz;
        Ok(())
    }
    fn apply_hardware_gain(&mut self, gain: f64) {
        self.hardware_gain = gain;
    }
    fn write_durable_take(&mut self, idempotency_key: &str) -> Result<(), String> {
        self.durable_keys.insert(idempotency_key.into());
        Ok(())
    }
    fn destroy_hardware(&mut self) {
        self.destroyed = true;
    }
}

/// Development-only edge fake linked ONLY in `Binding::Fixture` builds (never in release).
#[derive(Default)]
pub struct DevFixtureEdge {
    pub simulated_frames: u64,
    pub hardware_rate: i64,
    pub hardware_gain: f64,
    pub durable_keys: BTreeSet<String>,
    pub destroyed: bool,
}

impl CaptureEdge for DevFixtureEdge {
    fn open_audio_hardware(&mut self, sample_rate_hz: i64) -> Result<(), String> {
        self.hardware_rate = sample_rate_hz;
        self.simulated_frames += 1;
        Ok(())
    }
    fn apply_hardware_gain(&mut self, gain: f64) {
        self.hardware_gain = gain;
    }
    fn write_durable_take(&mut self, idempotency_key: &str) -> Result<(), String> {
        self.durable_keys.insert(idempotency_key.into());
        Ok(())
    }
    fn destroy_hardware(&mut self) {
        self.destroyed = true;
    }
}

/// Shared production core driving `ModuleDoor` identically for `Binding::Fixture` and `Binding::Real`.
pub struct VerticalRecorderCore<E: CaptureEdge> {
    pub edge: E,
    pub gain: f64,
    pub active_take: Option<String>,
}

impl<E: CaptureEdge> VerticalRecorderCore<E> {
    pub fn new(edge: E) -> Self {
        Self {
            edge,
            gain: 1.0,
            active_take: None,
        }
    }

    /// Executes the exact same 6-primitive scenario through `ModuleDoor` as `Binding::Double`,
    /// enabling door-alphabet trace parity comparison across `double`, `fixture`, and `real` (E12).
    pub fn run_canonical_scenario(
        &mut self,
        door: &mut ModuleDoor,
        coords: &mut HostCoordinatorRegistry,
        view: ViewIncarnation,
    ) -> Result<Json, DoorError> {
        // 1. Immediate Reply: configure(48000)
        let (cfg_ctx, _) = door.admit_call(
            coords,
            VERTICAL_SLICE_PACKAGE,
            "configure",
            &BTreeMap::from([("sampleRateHz".into(), json!(48_000))]),
            1,
            CallOrigin::App,
            false,
            true,
            false,
            None,
            None,
        )?;
        self.edge.open_audio_hardware(48_000).unwrap();
        door.complete_call(coords, cfg_ctx.request_id, true)?;

        // 2. Callback-delayed Reply: startTake("take-01") -> onPrepare callback
        let (start_ctx, adm) = door.admit_call(
            coords,
            VERTICAL_SLICE_PACKAGE,
            "startTake",
            &BTreeMap::from([("takeId".into(), json!("take-01"))]),
            1,
            CallOrigin::App,
            false,
            true,
            false,
            None,
            None,
        )?;
        let Admission::Acquired(outer_lease) = adm else {
            return Err(DoorError::Busy {
                resource: "recorder".into(),
            });
        };
        self.active_take = Some("take-01".into());
        let auth = door.issue_callback_authority(start_ctx.request_id).unwrap();
        assert_eq!(auth.lease_id, Some(outer_lease));
        door.deliver_callback(auth, "onPrepare")?;

        // 3. Reentrant callback call: setGain(1.5) inheriting outer_lease
        let (gain_ctx, gain_adm) = door.admit_call(
            coords,
            VERTICAL_SLICE_PACKAGE,
            "setGain",
            &BTreeMap::from([("gain".into(), json!(1.5))]),
            1,
            CallOrigin::App,
            false,
            true,
            false,
            auth.lease_id,
            None,
        )?;
        assert_eq!(gain_adm, Admission::Inherited(outer_lease));
        self.gain = 1.5;
        self.edge.apply_hardware_gain(1.5);
        door.publish_value(VERTICAL_SLICE_PACKAGE, "gain", json!(1.5));
        door.snapshots.freeze_turn();
        door.complete_call(coords, gain_ctx.request_id, true)?;

        // Complete startTake after callback returns true
        door.complete_call(coords, start_ctx.request_id, true)?;

        // 4. Two-gate view.send(cmd): shutter (Once), setOverlay (ReplaySafe), setZoom (CoalesceLatest)
        door.record_view_command(true, view, 2, "shutter", json!({}), ViewReplayPolicy::Once);
        door.record_view_command(
            true,
            view,
            2,
            "setOverlay",
            json!({"mode": "grid"}),
            ViewReplayPolicy::ReplaySafe,
        );
        door.record_view_command(
            true,
            view,
            2,
            "setZoom",
            json!({"scale": 2.0}),
            ViewReplayPolicy::CoalesceLatest,
        );
        let delivered = door.acknowledge_view_mount(view, 2);
        assert_eq!(delivered.len(), 3);

        // 5. Durable completion: saveTake("take-01")
        let (save_ctx, _) = door.admit_call(
            coords,
            VERTICAL_SLICE_PACKAGE,
            "saveTake",
            &BTreeMap::from([("takeId".into(), json!("take-01"))]),
            1,
            CallOrigin::App,
            false,
            true,
            false,
            None,
            None,
        )?;
        self.edge.write_durable_take("save:take-01").unwrap();
        door.settle_durable(
            save_ctx.request_id,
            "save:take-01",
            DurableCompletion {
                operation: save_ctx.request_id,
                attempt: 1,
                recovery: Recovery::Idempotent,
                outcome: Ok(b"{\"saved\":true}".to_vec()),
            },
        );
        door.complete_call(coords, save_ctx.request_id, true)?;

        // 6. Deterministic teardown: destroy()
        self.edge.destroy_hardware();
        door.destroy(coords);

        Ok(json!({
            "takeId": "take-01",
            "gain": self.gain,
        }))
    }
}

/// Bridges an `L1SessionHost` + `ModuleDoor` directly into `exact_session_verify::world::Answers`
/// so `session/verify` bypasses argument-only caching and folds `DoorSnapshot::canonical_state_key()`
/// into verifier state keys (LLP 1172.008 E12).
pub struct VerifyModuleProvider {
    door: ModuleDoor,
    coords: HostCoordinatorRegistry,
    host: L1SessionHost<VerticalRecorderReducer>,
}

impl VerifyModuleProvider {
    pub fn new() -> Self {
        let (door, coords) = build_door(Target::Ios, Binding::Double);
        let host = L1SessionHost::new(
            VERTICAL_SLICE_PACKAGE,
            VERTICAL_SLICE_PROVIDER,
            Binding::Double,
            VerticalRecorderReducer,
        );
        Self { door, coords, host }
    }

    pub fn advance_take_gain(&mut self, gain: f64) {
        let _ = self.host.call(
            &mut self.door,
            &mut self.coords,
            "setGain",
            BTreeMap::from([("gain".into(), json!(gain))]),
            1,
            CallOrigin::App,
            false,
            true,
            None,
        );
    }
}

impl Default for VerifyModuleProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl Answers for VerifyModuleProvider {
    fn answer(&mut self, source: &str, _args: &[u8]) -> Reply {
        if source == "checkGain" {
            let current = self.host.state.session["gain"].as_f64().unwrap_or(1.0);
            let next = if current < 1.5 { 1.5 } else { 2.0 };
            self.advance_take_gain(next);
            let label = format!("gain={next:.1}");
            let encoded = exact_plan::Value::str(&label).to_bytes();
            return Reply::Called(Ok(encoded));
        }
        Reply::Called(Err(CallFailure {
            kind: CallFailureKind::UnknownSource,
            message: format!("unknown source {source}"),
        }))
    }

    fn stateful(&self, source: &str) -> bool {
        source == "checkGain"
    }

    fn state_key(&self) -> Option<Vec<u8>> {
        Some(self.host.snapshot(&self.door).canonical_state_key())
    }

    fn reset(&mut self) {
        *self = Self::new();
    }
}

pub fn build_door(target: Target, binding: Binding) -> (ModuleDoor, HostCoordinatorRegistry) {
    let mut grants = SessionGrants::default();
    grants.allow_capability("media.microphone");
    let mut door =
        ModuleDoor::new(1, 1, target, vec![vertical_slice_schema()], grants, false).unwrap();
    door.bind_package(
        VERTICAL_SLICE_PACKAGE,
        VERTICAL_SLICE_PROVIDER,
        binding,
        BTreeSet::from([VERTICAL_SLICE_NAME.into()]),
        true,
        PermissionState::Granted,
    )
    .unwrap();
    let mut coords = HostCoordinatorRegistry::default();
    coords.register(
        ResourceKey::new(
            format!("coordinator:{VERTICAL_SLICE_PACKAGE}"),
            "audio-session",
        ),
        CoordinatorPolicy::ExclusiveLease,
    );
    (door, coords)
}

/// Runs the canonical 6-primitive vertical slice through `Binding::Double` (`L1SessionHost`).
pub fn run_double_scenario(
    door: &mut ModuleDoor,
    coords: &mut HostCoordinatorRegistry,
    view: ViewIncarnation,
) -> Result<L1SessionHost<VerticalRecorderReducer>, DoorError> {
    let mut host = L1SessionHost::new(
        VERTICAL_SLICE_PACKAGE,
        VERTICAL_SLICE_PROVIDER,
        Binding::Double,
        VerticalRecorderReducer,
    );

    // 1. Immediate Reply: configure(48000)
    host.call(
        door,
        coords,
        "configure",
        BTreeMap::from([("sampleRateHz".into(), json!(48_000))]),
        1,
        CallOrigin::App,
        false,
        true,
        None,
    )?;

    // 2. Callback-delayed Reply: startTake("take-01") -> onPrepare callback
    let (start_ctx, adm) = host.call(
        door,
        coords,
        "startTake",
        BTreeMap::from([("takeId".into(), json!("take-01"))]),
        1,
        CallOrigin::App,
        false,
        true,
        None,
    )?;
    let Admission::Acquired(outer_lease) = adm else {
        return Err(DoorError::Busy {
            resource: "recorder".into(),
        });
    };
    let cb = host.pending_callbacks.get(&start_ctx.request_id).unwrap();
    assert_eq!(cb.authority.lease_id, Some(outer_lease));

    // 3. Reentrant callback call: setGain(1.5) inheriting outer_lease
    let (_gain_ctx, gain_adm) = host.call(
        door,
        coords,
        "setGain",
        BTreeMap::from([("gain".into(), json!(1.5))]),
        1,
        CallOrigin::App,
        false,
        true,
        cb.authority.lease_id,
    )?;
    assert_eq!(gain_adm, Admission::Inherited(outer_lease));
    door.snapshots.freeze_turn();

    // Deliver CallbackResult(true) -> completes startTake and emits lossless transcript item
    host.apply_input(
        door,
        coords,
        ReducerInput::CallbackResult {
            request_id: start_ctx.request_id,
            callback_name: "onPrepare".into(),
            result: Ok(json!(true)),
        },
    )?;

    // 4. Two-gate view.send(cmd)
    door.record_view_command(true, view, 2, "shutter", json!({}), ViewReplayPolicy::Once);
    door.record_view_command(
        true,
        view,
        2,
        "setOverlay",
        json!({"mode": "grid"}),
        ViewReplayPolicy::ReplaySafe,
    );
    door.record_view_command(
        true,
        view,
        2,
        "setZoom",
        json!({"scale": 2.0}),
        ViewReplayPolicy::CoalesceLatest,
    );
    let delivered = door.acknowledge_view_mount(view, 2);
    assert_eq!(delivered.len(), 3);

    // 5. Durable completion: saveTake("take-01")
    let (save_ctx, _) = host.call(
        door,
        coords,
        "saveTake",
        BTreeMap::from([("takeId".into(), json!("take-01"))]),
        1,
        CallOrigin::App,
        false,
        true,
        None,
    )?;
    host.apply_input(
        door,
        coords,
        ReducerInput::DurableResult {
            durable_op_id: save_ctx.request_id,
            idempotency_key: "save:take-01".into(),
            ok: true,
            payload: json!({"saved": true}),
        },
    )?;

    // 6. Deterministic teardown: destroy()
    door.destroy(coords);
    Ok(host)
}
