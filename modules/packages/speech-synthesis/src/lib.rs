//! `@exact/speech-synthesis`: Cross-platform text-to-speech with `tvos` enabled,
//! utterance eviction, Apple rate-curve normalization, Android transient ducking audio
//! focus, safe UTF-16/UTF-8 word-boundary slicing, and deterministic `destroy()`
//! (LLP 1172.008.000 §3.5).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;

pub const PACKAGE_ID: &str = "@exact/speech-synthesis";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AndroidAudioFocusMode {
    /// Transient ducking so background music resumes cleanly instead of pausing permanently.
    GainTransientMayDuck,
    GainTransientExclusive,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Utterance {
    pub id: u64,
    pub text: String,
    pub rate: f32,
    pub android_engine: Option<String>,
    pub android_focus: AndroidAudioFocusMode,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpeechSynthesisError {
    Destroyed,
    EmptyText,
    InvalidRate,
}

/// Maps normalized W3C speech rate (`0.1..=10.0`, default `1.0`) onto Apple
/// `AVSpeechUtterance` linear range (`0.0..=1.0`, default `0.5`) smoothly.
pub fn w3c_rate_to_apple_rate(rate: f32) -> Result<f32, SpeechSynthesisError> {
    if !rate.is_finite() || !(0.1..=10.0).contains(&rate) {
        return Err(SpeechSynthesisError::InvalidRate);
    }
    if rate <= 1.0 {
        Ok(0.5 * ((rate - 0.1) / 0.9))
    } else {
        Ok(0.5 + 0.5 * ((rate - 1.0) / 9.0).sqrt())
    }
}

/// Safely slices a spoken word boundary without ever panicking on out-of-bounds or mid-UTF-8
/// offsets (closing Android `substring` OOB crashes).
pub fn safe_word_slice(text: &str, char_start: usize, char_len: usize) -> String {
    text.chars().skip(char_start).take(char_len).collect()
}

/// Session-scoped speech synthesizer that evicts finished/cancelled utterances and preserves
/// Android engine selection and transient ducking focus.
#[derive(Default)]
pub struct SpeechSynthesisSession {
    destroyed: bool,
    next_id: u64,
    active: BTreeMap<u64, Utterance>,
    cancelled_events: Vec<u64>,
}

impl SpeechSynthesisSession {
    pub fn speak(
        &mut self,
        text: &str,
        rate: f32,
        android_engine: Option<String>,
    ) -> Result<u64, SpeechSynthesisError> {
        if self.destroyed {
            return Err(SpeechSynthesisError::Destroyed);
        }
        if text.trim().is_empty() {
            return Err(SpeechSynthesisError::EmptyText);
        }
        let _ = w3c_rate_to_apple_rate(rate)?;
        self.next_id += 1;
        let id = self.next_id;
        self.active.insert(
            id,
            Utterance {
                id,
                text: text.into(),
                rate,
                android_engine,
                android_focus: AndroidAudioFocusMode::GainTransientMayDuck,
            },
        );
        Ok(id)
    }

    pub fn on_did_finish(&mut self, id: u64) -> bool {
        self.active.remove(&id).is_some()
    }

    pub fn on_did_cancel(&mut self, id: u64) -> bool {
        if self.active.remove(&id).is_some() {
            self.cancelled_events.push(id);
            true
        } else {
            false
        }
    }

    pub fn active_count(&self) -> usize {
        self.active.len()
    }

    pub fn cancelled_events(&self) -> &[u64] {
        &self.cancelled_events
    }

    pub fn destroy(&mut self) {
        self.destroyed = true;
        let ids: Vec<u64> = self.active.keys().copied().collect();
        self.active.clear();
        self.cancelled_events.extend(ids);
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Cross-platform text-to-speech with tvOS support, transient audio focus, and utterance eviction."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "core".into(),
            link_unit: "exact_pkg_speech_synth_core".into(),
            shared_rust_core: Some("exact-pkg-speech-synthesis".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Text-to-speech synthesis and cancellation.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: Target::ALL.to_vec(),
            targets: vec![
                supported(Target::Ios, "AVSpeechSynthesizer"),
                supported(Target::Macos, "AVSpeechSynthesizer"),
                supported(Target::Tvos, "AVSpeechSynthesizer"),
                supported(Target::Android, "AndroidTextToSpeech"),
                supported(Target::Web, "WebSpeechSynthesis"),
                supported(Target::Linux, "SpeechDispatcher"),
                supported(Target::Windows, "WinRtSpeechSynthesizer"),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "speak".into(),
            slice: "core".into(),
            affinity: ExecutionAffinity::Pool,
            sync_from_owner: false,
            args: vec![FieldDecl {
                name: "text".into(),
                ty: TypeRef::String {
                    max_bytes: Some(32768),
                },
                optional: false,
                doc: "Text to speak.".into(),
            }],
            result: TypeRef::Unit,
            errors: vec!["EmptyText".into(), "InvalidRate".into()],
            resources: vec![],
            coordinators: vec![],
            contention: ContentionPolicy::Queue,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![],
            requires_user_activation: false,
            requires_foreground: false,
            doc: "Queue a text utterance for synthesis.".into(),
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
pub struct SpeechSynthesisReducer;

impl L1Reducer for SpeechSynthesisReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "spokenCount": 0 }),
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
            if operation == "speak" {
                let c = next.session["spokenCount"].as_u64().unwrap_or(0) + 1;
                next.session["spokenCount"] = json!(c);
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
