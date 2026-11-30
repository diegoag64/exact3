//! `@exact/speech-recognition`: Cross-platform microphone and file/track speech recognition
//! delivering partial and final transcripts via push `LosslessStream` (eliminating 100 ms
//! polling, Apple force-unwrap crashes, and Android thread leaks; LLP 1172.008.000 §3.5).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_door::streams::LosslessStream;
use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::{BTreeSet, VecDeque};

pub const PACKAGE_ID: &str = "@exact/speech-recognition";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RecognitionSource {
    Microphone,
    AudioFile,
    AudioTrackPipe,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptSegment {
    pub seq: u64,
    pub text: String,
    pub is_final: bool,
    pub locale: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpeechRecognitionError {
    Destroyed,
    AlreadyListening,
    InvalidLocale(String),
    AndroidPipeRequiresApi33(u32),
}

/// Bounded off-audio-thread PCM buffer + lossless transcript push stream with task tracking.
pub struct SpeechRecognitionSession {
    destroyed: bool,
    active_task_ids: BTreeSet<u64>,
    audio_ring: VecDeque<Vec<i16>>,
    audio_ring_cap: usize,
    transcripts: LosslessStream<TranscriptSegment>,
    next_seq: u64,
}

impl SpeechRecognitionSession {
    pub fn new(audio_ring_cap: usize, stream_cap: u32) -> Self {
        Self {
            destroyed: false,
            active_task_ids: BTreeSet::new(),
            audio_ring: VecDeque::new(),
            audio_ring_cap: audio_ring_cap.max(1),
            transcripts: LosslessStream::new(stream_cap),
            next_seq: 0,
        }
    }

    pub fn start_task(
        &mut self,
        task_id: u64,
        source: RecognitionSource,
        locale: &str,
        android_api_level: Option<u32>,
    ) -> Result<(), SpeechRecognitionError> {
        if self.destroyed {
            return Err(SpeechRecognitionError::Destroyed);
        }
        if !self.active_task_ids.is_empty() {
            return Err(SpeechRecognitionError::AlreadyListening);
        }
        if locale.trim().is_empty() || locale.len() > 35 {
            return Err(SpeechRecognitionError::InvalidLocale(locale.into()));
        }
        if source == RecognitionSource::AudioTrackPipe {
            if let Some(api) = android_api_level {
                if api < 33 {
                    return Err(SpeechRecognitionError::AndroidPipeRequiresApi33(api));
                }
            }
        }
        self.active_task_ids.insert(task_id);
        Ok(())
    }

    /// Copies audio buffers into a bounded ring off the audio render thread (never grows unbounded).
    pub fn push_audio_frame(&mut self, samples: Vec<i16>) -> Result<(), SpeechRecognitionError> {
        if self.destroyed {
            return Err(SpeechRecognitionError::Destroyed);
        }
        if self.audio_ring.len() >= self.audio_ring_cap {
            self.audio_ring.pop_front();
        }
        self.audio_ring.push_back(samples);
        Ok(())
    }

    pub fn emit_transcript(
        &mut self,
        text: &str,
        is_final: bool,
        locale: &str,
    ) -> Result<(), SpeechRecognitionError> {
        if self.destroyed {
            return Err(SpeechRecognitionError::Destroyed);
        }
        self.next_seq += 1;
        let _ = self.transcripts.push(TranscriptSegment {
            seq: self.next_seq,
            text: text.into(),
            is_final,
            locale: locale.into(),
        });
        Ok(())
    }

    pub fn drain_transcripts(&mut self) -> Vec<TranscriptSegment> {
        let mut out = Vec::new();
        let _ = self.transcripts.drain_batch(128, |b| {
            out.extend_from_slice(b);
            Ok(())
        });
        out
    }

    pub fn cancel_task(&mut self, task_id: u64) -> bool {
        self.active_task_ids.remove(&task_id)
    }

    pub fn active_task_count(&self) -> usize {
        self.active_task_ids.len()
    }

    pub fn buffered_frames(&self) -> usize {
        self.audio_ring.len()
    }

    /// Cancels every tracked recognition task, drops audio ring, and ends stream cleanly.
    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.active_task_ids.clear();
        self.audio_ring.clear();
        self.transcripts.end_clean();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Push-streamed speech recognition from microphone, files, and audio pipes.".into(),
        allowed_profiles: vec![],
        coordinators: vec![CoordinatorDecl {
            name: "audio-capture-session".into(),
            policy: CoordinatorPolicy::Share,
        }],
        shapes: vec![ShapeDecl {
            name: "TranscriptSegment".into(),
            fields: vec![
                FieldDecl {
                    name: "text".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(8192),
                    },
                    optional: false,
                    doc: "Recognized transcript text.".into(),
                },
                FieldDecl {
                    name: "isFinal".into(),
                    ty: TypeRef::Bool,
                    optional: false,
                    doc: "Whether this segment is finalized.".into(),
                },
            ],
            doc: "Partial or final speech recognition segment.".into(),
        }],
        enums: vec![],
        slices: vec![
            SliceDecl {
                name: "file".into(),
                link_unit: "exact_pkg_speech_rec_file".into(),
                shared_rust_core: Some("exact-pkg-speech-recognition".into()),
                host_services: vec![],
                grants: vec![GrantSpec::Capability {
                    name: "speech.recognize".into(),
                }],
                contributions: vec![BundleContribution::InfoPlist {
                    key: "NSSpeechRecognitionUsageDescription".into(),
                    value: "Transcribe spoken audio.".into(),
                }],
                required_config_keys: vec![],
                doc: "File and audio-track pipe recognition without microphone grant.".into(),
            },
            SliceDecl {
                name: "microphone".into(),
                link_unit: "exact_pkg_speech_rec_mic".into(),
                shared_rust_core: Some("exact-pkg-speech-recognition".into()),
                host_services: vec![],
                grants: vec![
                    GrantSpec::Capability {
                        name: "speech.recognize".into(),
                    },
                    GrantSpec::Capability {
                        name: "media.microphone".into(),
                    },
                ],
                contributions: vec![
                    BundleContribution::InfoPlist {
                        key: "NSMicrophoneUsageDescription".into(),
                        value: "Listen to speech for transcription.".into(),
                    },
                    BundleContribution::AndroidPermission {
                        name: "android.permission.RECORD_AUDIO".into(),
                    },
                ],
                required_config_keys: vec![],
                doc: "Live microphone speech recognition.".into(),
            },
        ],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Android, Target::Web],
            targets: vec![
                supported(Target::Ios, "SFSpeechRecognizer", ReceiptClass::Attended),
                supported(Target::Macos, "SFSpeechRecognizer", ReceiptClass::Attended),
                supported(
                    Target::Android,
                    "AndroidSpeechRecognizer",
                    ReceiptClass::Attended,
                ),
                supported(
                    Target::Web,
                    "WebSpeechRecognition",
                    ReceiptClass::Unattended,
                ),
                refused(Target::Tvos, "SFSpeechRecognizer is unavailable on tvOS."),
                refused(
                    Target::Linux,
                    "No standard OS speech recognition daemon on Linux.",
                ),
                refused(
                    Target::Windows,
                    "On-device speech engine varies by language pack.",
                ),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "startListening".into(),
            slice: "microphone".into(),
            affinity: ExecutionAffinity::Pool,
            sync_from_owner: false,
            args: vec![FieldDecl {
                name: "locale".into(),
                ty: TypeRef::String {
                    max_bytes: Some(35),
                },
                optional: false,
                doc: "BCP-47 recognition locale.".into(),
            }],
            result: TypeRef::Unit,
            errors: vec!["AlreadyListening".into(), "InvalidLocale".into()],
            resources: vec![ResourceKey::new(PACKAGE_ID, "recognizer")],
            coordinators: vec!["audio-capture-session".into()],
            contention: ContentionPolicy::Busy,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![
                GrantSpec::Capability {
                    name: "speech.recognize".into(),
                },
                GrantSpec::Capability {
                    name: "media.microphone".into(),
                },
            ],
            requires_user_activation: false,
            requires_foreground: true,
            doc: "Start live microphone speech recognition.".into(),
        }],
        published_values: vec![],
        streams: vec![StreamDecl {
            name: "transcripts".into(),
            slice: "file".into(),
            item: TypeRef::Named {
                name: "TranscriptSegment".into(),
            },
            contract: StreamContract::Lossless { capacity: 128 },
            grants: vec![GrantSpec::Capability {
                name: "speech.recognize".into(),
            }],
            doc: "Ordered lossless stream of partial and final transcripts.".into(),
        }],
        views: vec![],
        activation_roots: vec![],
    }
}

fn supported(target: Target, binding: &str, receipt_class: ReceiptClass) -> TargetSupport {
    TargetSupport {
        target,
        supported: true,
        min_os: None,
        refusal_reason: None,
        binding: Some(binding.into()),
        predicates: vec![],
        receipt_class,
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
pub struct SpeechRecognitionReducer;

impl L1Reducer for SpeechRecognitionReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "listening": false }),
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
            if operation == "startListening" {
                next.session["listening"] = json!(true);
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
