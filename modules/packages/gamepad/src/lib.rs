//! `@exact/gamepad`: Cross-platform game controller input via `GCController`,
//! Android `InputDevice`, Linux evdev, Web Gamepad, and `Windows.Gaming.Input`
//! (lifting Windows XInput's 4-controller ceiling), over a `LossTolerantStream`
//! with `Gap` records (LLP 1172.008.000 §2, §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_door::streams::{LossTolerantRecord, LossTolerantStream};
use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};

pub const PACKAGE_ID: &str = "@exact/gamepad";
pub const MAX_CONTROLLERS: usize = 16;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GamepadSnapshot {
    pub controller_index: u8,
    pub buttons_mask: u32,
    pub axes: [f32; 4],
    pub timestamp_ms: u64,
}

/// Applies symmetric radial deadzone and rescales remaining axis range smoothly to `[-1.0, 1.0]`.
pub fn normalize_axis(raw: f32, deadzone: f32) -> f32 {
    if !raw.is_finite() {
        return 0.0;
    }
    let dz = deadzone.clamp(0.0, 0.9);
    let clamped = raw.clamp(-1.0, 1.0);
    let abs = clamped.abs();
    if abs <= dz {
        0.0
    } else {
        let scaled = (abs - dz) / (1.0 - dz);
        scaled.copysign(clamped)
    }
}

/// Loss-tolerant controller frame stream retaining in-order `Gap` records across overruns.
pub struct GamepadStream {
    stream: LossTolerantStream<GamepadSnapshot>,
}

impl GamepadStream {
    pub fn new(capacity: u32) -> Self {
        Self {
            stream: LossTolerantStream::new(capacity),
        }
    }

    pub fn push_snapshot(&mut self, snap: GamepadSnapshot) {
        self.stream.push(snap);
    }

    pub fn drain(&mut self, max_items: usize) -> Vec<LossTolerantRecord<GamepadSnapshot>> {
        let mut out = Vec::new();
        let _ = self.stream.drain_batch(max_items, |batch| {
            out.extend_from_slice(batch);
            Ok(())
        });
        out
    }

    pub fn destroy(&mut self) {
        self.stream.end();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Game controller input beyond XInput limits with loss-tolerant input streams.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "gamepad".into(),
            link_unit: "exact_pkg_gamepad_core".into(),
            shared_rust_core: Some("exact-pkg-gamepad".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Controller discovery, polling snapshots, and rumble.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: Target::ALL.to_vec(),
            targets: vec![
                supported(Target::Ios, "GCControllerProvider"),
                supported(Target::Macos, "GCControllerProvider"),
                supported(Target::Tvos, "GCControllerProvider"),
                supported(Target::Android, "AndroidInputDeviceGamepad"),
                supported(Target::Web, "WebGamepadApiProvider"),
                supported(Target::Linux, "EvdevGamepadProvider"),
                supported(Target::Windows, "WindowsGamingInputProvider"),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            op(
                "listControllers",
                "List connected game controllers (up to 16).",
            ),
            op("rumble", "Trigger controller motor vibration."),
        ],
        published_values: vec![],
        streams: vec![StreamDecl {
            name: "inputs".into(),
            slice: "gamepad".into(),
            item: TypeRef::String {
                max_bytes: Some(512),
            },
            contract: StreamContract::LossTolerant { capacity: 32 },
            grants: vec![],
            doc: "Loss-tolerant gamepad state stream with Gap records.".into(),
        }],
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
        receipt_class: ReceiptClass::PeripheralRig,
    }
}

fn op(name: &str, doc: &str) -> OperationDecl {
    OperationDecl {
        name: name.into(),
        slice: "gamepad".into(),
        affinity: ExecutionAffinity::Pool,
        sync_from_owner: false,
        args: vec![],
        result: TypeRef::Unit,
        errors: vec!["Disconnected".into()],
        resources: vec![],
        coordinators: vec![],
        contention: ContentionPolicy::Queue,
        retain_lease_across_callbacks: false,
        callbacks: vec![],
        durable: None,
        grants: vec![],
        requires_user_activation: false,
        requires_foreground: false,
        doc: doc.into(),
    }
}

#[derive(Default)]
pub struct GamepadReducer;

impl L1Reducer for GamepadReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "connected": [] }),
            durable: Json::Null,
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        _env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let mut next = state.clone();
        match input {
            ReducerInput::Stimulus { payload, .. } => {
                if let Some(id) = payload.get("connectedId").and_then(Json::as_str) {
                    if let Some(arr) = next.session["connected"].as_array_mut() {
                        if arr.len() < MAX_CONTROLLERS {
                            arr.push(json!(id));
                        }
                    }
                }
                (next, vec![])
            }
            ReducerInput::Call {
                request_id,
                operation,
                ..
            } if operation == "listControllers" => (
                next,
                vec![ReducerEffect::Reply {
                    request_id: *request_id,
                    result: Ok(state.session["connected"].clone()),
                }],
            ),
            _ => (next, vec![]),
        }
    }
}
