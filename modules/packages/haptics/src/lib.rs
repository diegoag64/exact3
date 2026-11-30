//! `@exact/haptics`: Rich Core Haptics AHAP waveforms and Android `VibrationEffect`
//! amplitude envelopes extracted from built-in CSS press haptics (LLP 1172.008.000 §1.2, §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};

pub const PACKAGE_ID: &str = "@exact/haptics";
pub const MAX_PATTERN_EVENTS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HapticEventKind {
    Transient,
    Continuous,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct HapticEvent {
    pub kind: HapticEventKind,
    pub time_ms: u32,
    pub duration_ms: u32,
    pub intensity: f32,
    pub sharpness: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AndroidWaveform {
    pub timings_ms: Vec<u32>,
    pub amplitudes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HapticsError {
    EmptyPattern,
    TooManyEvents(usize),
    InvalidParameter(String),
}

/// Validates Core Haptics AHAP-compatible events and compiles them into an Android
/// `VibrationEffect.createWaveform(timings, amplitudes, -1)` envelope.
pub fn compile_android_waveform(events: &[HapticEvent]) -> Result<AndroidWaveform, HapticsError> {
    if events.is_empty() {
        return Err(HapticsError::EmptyPattern);
    }
    if events.len() > MAX_PATTERN_EVENTS {
        return Err(HapticsError::TooManyEvents(events.len()));
    }
    let mut sorted = events.to_vec();
    sorted.sort_by_key(|e| e.time_ms);

    let mut timings_ms = Vec::new();
    let mut amplitudes = Vec::new();
    let mut cursor_ms = 0u32;

    for ev in &sorted {
        if !ev.intensity.is_finite()
            || !ev.sharpness.is_finite()
            || !(0.0..=1.0).contains(&ev.intensity)
            || !(0.0..=1.0).contains(&ev.sharpness)
        {
            return Err(HapticsError::InvalidParameter(
                "intensity and sharpness must be finite in 0.0..=1.0".into(),
            ));
        }
        if ev.kind == HapticEventKind::Continuous && ev.duration_ms == 0 {
            return Err(HapticsError::InvalidParameter(
                "continuous haptic event requires duration_ms > 0".into(),
            ));
        }
        if ev.time_ms > cursor_ms {
            timings_ms.push(ev.time_ms - cursor_ms);
            amplitudes.push(0);
            cursor_ms = ev.time_ms;
        }
        let dur = if ev.kind == HapticEventKind::Transient {
            ev.duration_ms.clamp(10, 40)
        } else {
            ev.duration_ms
        };
        let amp = ((ev.intensity * 255.0).round() as u8).max(1);
        timings_ms.push(dur);
        amplitudes.push(amp);
        cursor_ms = cursor_ms.saturating_add(dur);
    }
    Ok(AndroidWaveform {
        timings_ms,
        amplitudes,
    })
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Rich Core Haptics AHAP patterns and Android VibrationEffect waveforms.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "waveforms".into(),
            link_unit: "exact_pkg_haptics_waveforms".into(),
            shared_rust_core: Some("exact-pkg-haptics".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![BundleContribution::AndroidPermission {
                name: "android.permission.VIBRATE".into(),
            }],
            required_config_keys: vec![],
            doc: "Programmable haptic curves and waveforms.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Android, Target::Web],
            targets: vec![
                supported(Target::Ios, "CoreHapticsEngine"),
                supported(Target::Android, "AndroidVibrationEffect"),
                supported(Target::Web, "NavigatorVibrate"),
                refused(
                    Target::Macos,
                    "Continuous AHAP curves target iOS/Android motors.",
                ),
                refused(Target::Tvos, "tvOS has no haptic engine."),
                refused(
                    Target::Linux,
                    "Desktop Linux has no standard haptic actuator API.",
                ),
                refused(
                    Target::Windows,
                    "Desktop Windows has no standard haptic actuator API.",
                ),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "playPattern".into(),
            slice: "waveforms".into(),
            affinity: ExecutionAffinity::Pool,
            sync_from_owner: false,
            args: vec![],
            result: TypeRef::Unit,
            errors: vec!["EmptyPattern".into(), "InvalidParameter".into()],
            resources: vec![],
            coordinators: vec![],
            contention: ContentionPolicy::Queue,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![],
            requires_user_activation: false,
            requires_foreground: true,
            doc: "Play a validated AHAP / VibrationEffect haptic waveform.".into(),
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
pub struct HapticsReducer;

impl L1Reducer for HapticsReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "played": 0 }),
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
            ..
        } = input
        {
            if operation == "playPattern" {
                let c = next.session["played"].as_u64().unwrap_or(0) + 1;
                next.session["played"] = json!(c);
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
