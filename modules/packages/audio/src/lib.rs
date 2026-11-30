//! `@exact/audio`: Extracted multitrack sample mixer and frame-accurate sequencer
//! with AAudio `USAGE_GAME` / FastMixer framing, preloaded sample banks (eliminating
//! idle multi-WAV main-thread reload stalls), and Linux/Windows parity
//! (LLP 1172.008.000 §1.2, §2).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;

pub const PACKAGE_ID: &str = "@exact/audio";
pub const MAX_POLYPHONY: usize = 32;
pub const MAX_PRELOADED_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SampleBuffer {
    pub id: String,
    pub sample_rate_hz: u32,
    pub channels: u8,
    pub frames: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActiveVoice {
    pub voice_id: u64,
    pub sample_id: String,
    pub start_frame: u64,
    pub cursor: usize,
    pub gain: f32,
    pub loop_sample: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioError {
    InvalidSampleRate(u32),
    InvalidChannels(u8),
    BankMemoryExceeded,
    UnknownSample(String),
    InvalidGain,
}

/// Preloaded multitrack mixer that stays resident across idle pauses so triggering a
/// sample never reloads WAVs on the main thread.
#[derive(Clone, Debug)]
pub struct SampleSequencer {
    sample_rate_hz: u32,
    samples: BTreeMap<String, SampleBuffer>,
    bank_bytes: usize,
    voices: Vec<ActiveVoice>,
    next_voice_id: u64,
    current_frame: u64,
}

impl SampleSequencer {
    pub fn new(sample_rate_hz: u32) -> Result<Self, AudioError> {
        if !(8_000..=192_000).contains(&sample_rate_hz) {
            return Err(AudioError::InvalidSampleRate(sample_rate_hz));
        }
        Ok(Self {
            sample_rate_hz,
            samples: BTreeMap::new(),
            bank_bytes: 0,
            voices: Vec::new(),
            next_voice_id: 1,
            current_frame: 0,
        })
    }

    pub fn preload(&mut self, buf: SampleBuffer) -> Result<(), AudioError> {
        if !(8_000..=192_000).contains(&buf.sample_rate_hz) {
            return Err(AudioError::InvalidSampleRate(buf.sample_rate_hz));
        }
        if buf.channels == 0 || buf.channels > 2 {
            return Err(AudioError::InvalidChannels(buf.channels));
        }
        let added_bytes = buf.frames.len() * std::mem::size_of::<f32>();
        let replaced_bytes = self
            .samples
            .get(&buf.id)
            .map(|old| old.frames.len() * std::mem::size_of::<f32>())
            .unwrap_or(0);
        if self.bank_bytes - replaced_bytes + added_bytes > MAX_PRELOADED_BYTES {
            return Err(AudioError::BankMemoryExceeded);
        }
        self.bank_bytes = self.bank_bytes - replaced_bytes + added_bytes;
        self.samples.insert(buf.id.clone(), buf);
        Ok(())
    }

    pub fn trigger(
        &mut self,
        sample_id: &str,
        at_frame: u64,
        gain: f32,
        loop_sample: bool,
    ) -> Result<u64, AudioError> {
        if !self.samples.contains_key(sample_id) {
            return Err(AudioError::UnknownSample(sample_id.into()));
        }
        if !gain.is_finite() || !(0.0..=2.0).contains(&gain) {
            return Err(AudioError::InvalidGain);
        }
        if self.voices.len() >= MAX_POLYPHONY {
            // Voice stealing: drop oldest voice to remain bounded on real-time audio threads.
            self.voices.remove(0);
        }
        let voice_id = self.next_voice_id;
        self.next_voice_id += 1;
        self.voices.push(ActiveVoice {
            voice_id,
            sample_id: sample_id.into(),
            start_frame: at_frame.max(self.current_frame),
            cursor: 0,
            gain,
            loop_sample,
        });
        Ok(voice_id)
    }

    /// Renders `frame_count` mono-mixed output frames without heap-allocating sample banks.
    pub fn render_frames(&mut self, frame_count: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; frame_count];
        for (i, slot) in out.iter_mut().enumerate() {
            let f = self.current_frame + i as u64;
            let mut sum = 0.0f32;
            for voice in &mut self.voices {
                if f < voice.start_frame {
                    continue;
                }
                if let Some(buf) = self.samples.get(&voice.sample_id) {
                    if buf.frames.is_empty() {
                        continue;
                    }
                    if voice.cursor < buf.frames.len() {
                        sum += buf.frames[voice.cursor] * voice.gain;
                        voice.cursor += 1;
                        if voice.cursor >= buf.frames.len() && voice.loop_sample {
                            voice.cursor = 0;
                        }
                    }
                }
            }
            *slot = sum.clamp(-1.0, 1.0);
        }
        self.current_frame += frame_count as u64;
        self.voices.retain(|v| {
            v.loop_sample
                || self
                    .samples
                    .get(&v.sample_id)
                    .is_some_and(|b| v.cursor < b.frames.len())
        });
        out
    }

    pub fn active_voice_count(&self) -> usize {
        self.voices.len()
    }

    pub fn sample_rate_hz(&self) -> u32 {
        self.sample_rate_hz
    }

    pub fn destroy(&mut self) {
        self.voices.clear();
        self.samples.clear();
        self.bank_bytes = 0;
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Low-latency multitrack sample bank and frame-accurate audio sequencer.".into(),
        allowed_profiles: vec![],
        coordinators: vec![CoordinatorDecl {
            name: "audio-session".into(),
            policy: CoordinatorPolicy::Share,
        }],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "sequencer".into(),
            link_unit: "exact_pkg_audio_sequencer".into(),
            shared_rust_core: Some("exact-pkg-audio".into()),
            host_services: vec!["AudioSession".into()],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Preloaded multitrack sample sequencer over AVAudioEngine, AAudio USAGE_GAME, WebAudio, ALSA/PipeWire, and WASAPI.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: Target::ALL.to_vec(),
            targets: vec![
                supported(Target::Ios, "AVAudioEngineSequencer"),
                supported(Target::Macos, "AVAudioEngineSequencer"),
                supported(Target::Tvos, "AVAudioEngineSequencer"),
                supported(Target::Android, "AAudioFastMixerSequencer"),
                supported(Target::Web, "WebAudioWorkletSequencer"),
                supported(Target::Linux, "PipeWireAlsaSequencer"),
                supported(Target::Windows, "WasapiLowLatencySequencer"),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            op("preloadSample", TypeRef::Unit, "Decode and pin a sample buffer off main."),
            op("triggerSample", TypeRef::Int { min: Some(1), max: None }, "Schedule a preloaded sample at an audio frame."),
            op("stopVoice", TypeRef::Unit, "Stop an active voice."),
        ],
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

fn op(name: &str, result: TypeRef, doc: &str) -> OperationDecl {
    OperationDecl {
        name: name.into(),
        slice: "sequencer".into(),
        affinity: ExecutionAffinity::Pool,
        sync_from_owner: false,
        args: vec![],
        result,
        errors: vec!["UnknownSample".into(), "BankMemoryExceeded".into()],
        resources: vec![],
        coordinators: vec!["audio-session".into()],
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
pub struct AudioReducer;

impl L1Reducer for AudioReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "loaded": [], "nextVoice": 1 }),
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
        if let ReducerInput::Call {
            request_id,
            operation,
            args,
        } = input
        {
            match operation.as_str() {
                "preloadSample" => {
                    if let Some(id) = args.get("id").and_then(Json::as_str) {
                        if let Some(arr) = next.session["loaded"].as_array_mut() {
                            if !arr.iter().any(|v| v.as_str() == Some(id)) {
                                arr.push(json!(id));
                            }
                        }
                    }
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(Json::Null),
                        }],
                    );
                }
                "triggerSample" => {
                    let voice = next.session["nextVoice"].as_u64().unwrap_or(1);
                    next.session["nextVoice"] = json!(voice + 1);
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(json!(voice)),
                        }],
                    );
                }
                _ => {}
            }
        }
        (next, vec![])
    }
}
