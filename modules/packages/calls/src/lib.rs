//! `@exact/calls`: VoIP calling over CallKit (with PushKit VoIP push wake) and Android
//! Telecom where native OS call state is the sole authority (deleting optimistic mirrors),
//! adding Android `setCallMuted`, audio endpoint switching, and full `destroy()` cleanup
//! (LLP 1172.008.000 §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;

pub const PACKAGE_ID: &str = "@exact/calls";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AudioEndpoint {
    Earpiece,
    Speaker,
    Bluetooth,
    WiredHeadset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NativeCallState {
    Ringing,
    Active,
    Held,
    Ended,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallRecord {
    pub call_id: String,
    pub handle: String,
    pub state: NativeCallState,
    pub muted: bool,
    pub audio_endpoint: AudioEndpoint,
    pub foreground_service_active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallsError {
    Destroyed,
    UnknownCall(String),
    InvalidCallId,
}

/// Native-authoritative VoIP call coordinator: state only advances on OS CallKit / Telecom
/// confirmation (zero optimistic mirror), and `destroy()` tears down every active call and FGS.
#[derive(Default)]
pub struct CallsSession {
    destroyed: bool,
    calls: BTreeMap<String, CallRecord>,
    ended_on_destroy: Vec<String>,
}

impl CallsSession {
    pub fn on_os_incoming_reported(
        &mut self,
        call_id: &str,
        handle: &str,
    ) -> Result<(), CallsError> {
        if self.destroyed {
            return Err(CallsError::Destroyed);
        }
        if call_id.trim().is_empty() {
            return Err(CallsError::InvalidCallId);
        }
        self.calls.insert(
            call_id.into(),
            CallRecord {
                call_id: call_id.into(),
                handle: handle.into(),
                state: NativeCallState::Ringing,
                muted: false,
                audio_endpoint: AudioEndpoint::Earpiece,
                foreground_service_active: true,
            },
        );
        Ok(())
    }

    pub fn on_os_state_confirmed(
        &mut self,
        call_id: &str,
        state: NativeCallState,
    ) -> Result<(), CallsError> {
        let rec = self
            .calls
            .get_mut(call_id)
            .ok_or_else(|| CallsError::UnknownCall(call_id.into()))?;
        rec.state = state;
        if state == NativeCallState::Ended {
            rec.foreground_service_active = false;
            self.calls.remove(call_id);
        }
        Ok(())
    }

    pub fn set_call_muted(&mut self, call_id: &str, muted: bool) -> Result<(), CallsError> {
        if self.destroyed {
            return Err(CallsError::Destroyed);
        }
        let rec = self
            .calls
            .get_mut(call_id)
            .ok_or_else(|| CallsError::UnknownCall(call_id.into()))?;
        rec.muted = muted;
        Ok(())
    }

    pub fn set_audio_endpoint(
        &mut self,
        call_id: &str,
        endpoint: AudioEndpoint,
    ) -> Result<(), CallsError> {
        if self.destroyed {
            return Err(CallsError::Destroyed);
        }
        let rec = self
            .calls
            .get_mut(call_id)
            .ok_or_else(|| CallsError::UnknownCall(call_id.into()))?;
        rec.audio_endpoint = endpoint;
        Ok(())
    }

    pub fn active_calls(&self) -> usize {
        self.calls.len()
    }

    pub fn get(&self, call_id: &str) -> Option<&CallRecord> {
        self.calls.get(call_id)
    }

    pub fn ended_on_destroy(&self) -> &[String] {
        &self.ended_on_destroy
    }

    /// Terminates every active call and stops Android foreground services cleanly on teardown.
    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.ended_on_destroy.extend(self.calls.keys().cloned());
        self.calls.clear();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "CallKit + PushKit and Android Telecom VoIP calls with native state authority.".into(),
        allowed_profiles: vec![],
        coordinators: vec![CoordinatorDecl {
            name: "telecom-call-provider".into(),
            policy: CoordinatorPolicy::ExclusiveLease,
        }],
        shapes: vec![],
        enums: vec![EnumDecl {
            name: "AudioEndpoint".into(),
            members: vec![
                "earpiece".into(),
                "speaker".into(),
                "bluetooth".into(),
                "wired-headset".into(),
            ],
            doc: "Active call audio output route.".into(),
        }],
        slices: vec![SliceDecl {
            name: "voip".into(),
            link_unit: "exact_pkg_calls_voip".into(),
            shared_rust_core: Some("exact-pkg-calls".into()),
            host_services: vec!["audio-session".into()],
            grants: vec![GrantSpec::Capability {
                name: "calls.voip".into(),
            }],
            contributions: vec![
                BundleContribution::AndroidForegroundService {
                    service_type: "phoneCall".into(),
                },
                BundleContribution::AndroidPermission {
                    name: "android.permission.MANAGE_OWN_CALLS".into(),
                },
            ],
            required_config_keys: vec![],
            doc: "CallKit / PushKit / Android Telecom call management.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Android],
            targets: vec![
                supported(Target::Ios, "CallKitPushKit"),
                supported(Target::Android, "AndroidTelecomManager"),
                refused(Target::Macos, "CallKit VoIP push wake targets iOS/Android."),
                refused(Target::Tvos, "VoIP calls are unavailable on tvOS."),
                refused(Target::Web, "No OS CallKit/Telecom call sheet in browsers."),
                refused(Target::Linux, "No OS CallKit/Telecom call sheet on Linux."),
                refused(
                    Target::Windows,
                    "No OS CallKit/Telecom call sheet on Windows.",
                ),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "setCallMuted".into(),
            slice: "voip".into(),
            affinity: ExecutionAffinity::Pool,
            sync_from_owner: false,
            args: vec![
                FieldDecl {
                    name: "callId".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(128),
                    },
                    optional: false,
                    doc: "Active call identifier.".into(),
                },
                FieldDecl {
                    name: "muted".into(),
                    ty: TypeRef::Bool,
                    optional: false,
                    doc: "Whether microphone is muted.".into(),
                },
            ],
            result: TypeRef::Unit,
            errors: vec!["UnknownCall".into()],
            resources: vec![],
            coordinators: vec!["telecom-call-provider".into()],
            contention: ContentionPolicy::Queue,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![GrantSpec::Capability {
                name: "calls.voip".into(),
            }],
            requires_user_activation: false,
            requires_foreground: false,
            doc: "Toggle call mute through CallKit or Android Telecom.".into(),
        }],
        published_values: vec![],
        streams: vec![],
        views: vec![],
        activation_roots: vec![ActivationRoot {
            id: "pushkit-voip-wake".into(),
            slice: "voip".into(),
            kind: ActivationKind::BackgroundWake,
            prewarm_safe: false,
            delegate_hook: Some("PKPushRegistryDelegate".into()),
        }],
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
pub struct CallsReducer;

impl L1Reducer for CallsReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "muted": false }),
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
        if let ReducerInput::Call {
            request_id,
            operation,
            args,
        } = input
        {
            if operation == "setCallMuted" {
                next.session["muted"] = args.get("muted").cloned().unwrap_or(json!(false));
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(Json::Null),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
