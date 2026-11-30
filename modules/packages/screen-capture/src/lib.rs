//! `@exact/screen-capture`: Unified still and live screen capture on ScreenCaptureKit
//! (macOS), Windows Graphics Capture, Linux PipeWire / XDG Desktop Portal, and Web
//! `getDisplayMedia`, pulled out of core hosts (LLP 1172.008.000 §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_door::streams::{LossTolerantRecord, LossTolerantStream};
use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const PACKAGE_ID: &str = "@exact/screen-capture";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureFrameMeta {
    pub width: u32,
    pub height: u32,
    pub timestamp_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScreenCaptureError {
    Destroyed,
    InvalidFrameRate(u32),
    AlreadyStreaming,
}

pub struct ScreenCaptureSession {
    destroyed: bool,
    streaming: bool,
    target_fps: u32,
    frames: LossTolerantStream<CaptureFrameMeta>,
}

impl ScreenCaptureSession {
    pub fn new(buffer_cap: u32) -> Self {
        Self {
            destroyed: false,
            streaming: false,
            target_fps: 30,
            frames: LossTolerantStream::new(buffer_cap),
        }
    }

    pub fn start_live(&mut self, fps: u32) -> Result<(), ScreenCaptureError> {
        if self.destroyed {
            return Err(ScreenCaptureError::Destroyed);
        }
        if self.streaming {
            return Err(ScreenCaptureError::AlreadyStreaming);
        }
        if !(1..=120).contains(&fps) {
            return Err(ScreenCaptureError::InvalidFrameRate(fps));
        }
        self.target_fps = fps;
        self.streaming = true;
        Ok(())
    }

    pub fn push_frame(&mut self, meta: CaptureFrameMeta) -> Result<(), ScreenCaptureError> {
        if self.destroyed {
            return Err(ScreenCaptureError::Destroyed);
        }
        self.frames.push(meta);
        Ok(())
    }

    pub fn drain_frames(&mut self, max_batch: usize) -> Vec<LossTolerantRecord<CaptureFrameMeta>> {
        let mut out = Vec::new();
        let _ = self.frames.drain_batch(max_batch, |b| {
            out.extend_from_slice(b);
            Ok(())
        });
        out
    }

    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.streaming = false;
        self.frames.end();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Still and live display/window screen capture on ScreenCaptureKit, WGC, PipeWire, and Web."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "capture".into(),
            link_unit: "exact_pkg_screen_capture_core".into(),
            shared_rust_core: Some("exact-pkg-screen-capture".into()),
            host_services: vec!["image-handle".into()],
            grants: vec![GrantSpec::Capability {
                name: "screen.capture".into(),
            }],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Still and live screen capture.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Macos, Target::Windows, Target::Linux, Target::Web],
            targets: vec![
                supported(Target::Macos, "ScreenCaptureKit"),
                supported(Target::Windows, "WindowsGraphicsCapture"),
                supported(Target::Linux, "PipeWireXdgScreenCastPortal"),
                supported(Target::Web, "GetDisplayMedia"),
                refused(Target::Ios, "System screen capture uses ReplayKit broadcast extension."),
                refused(Target::Tvos, "Screen capture is unavailable on tvOS."),
                refused(Target::Android, "Screen capture requires MediaProjection foreground service."),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "captureStill".into(),
            slice: "capture".into(),
            affinity: ExecutionAffinity::Pool,
            sync_from_owner: false,
            args: vec![],
            result: TypeRef::String {
                max_bytes: Some(1024),
            },
            errors: vec!["PermissionDenied".into()],
            resources: vec![],
            coordinators: vec![],
            contention: ContentionPolicy::Queue,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![GrantSpec::Capability {
                name: "screen.capture".into(),
            }],
            requires_user_activation: true,
            requires_foreground: true,
            doc: "Capture a single display or window frame.".into(),
        }],
        published_values: vec![],
        streams: vec![StreamDecl {
            name: "frames".into(),
            slice: "capture".into(),
            item: TypeRef::Bytes {
                max_bytes: Some(65536),
            },
            contract: StreamContract::LossTolerant { capacity: 8 },
            grants: vec![GrantSpec::Capability {
                name: "screen.capture".into(),
            }],
            doc: "Loss-tolerant live screen frame stream with Gap reporting.".into(),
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
pub struct ScreenCaptureReducer;

impl L1Reducer for ScreenCaptureReducer {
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
            if operation == "captureStill" {
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!("doc:/1/screen.png")),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
