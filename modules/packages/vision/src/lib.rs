//! `@exact/vision`: Merged barcode, face, and text detection over one bounded-downsampling
//! still loader and one off-main-thread live camera frame analyzer with pluggable
//! closure-scoped detector slices (`barcode`, `face`, `text`) and opt-in Android
//! non-Latin OCR script packs (LLP 1172.008.000 §3.5).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const PACKAGE_ID: &str = "@exact/vision";
pub const MAX_ANALYSIS_DIMENSION_PX: u32 = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OcrScriptPack {
    Latin,
    Chinese,
    Devanagari,
    Japanese,
    Korean,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameRotationDeg {
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FacePose {
    /// Canonical right-handed yaw/pitch/roll in degrees (`-180..=180`), unified across
    /// Apple Vision and Android ML Kit conventions.
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub roll_deg: f32,
    pub left_eye_open_prob: f32,
    pub right_eye_open_prob: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VisionError {
    Destroyed,
    InvalidImageDimensions { width: u32, height: u32 },
    ScriptPackNotInstalled(OcrScriptPack),
    InvalidPose,
}

/// Computes bounded downsampling target dimensions preserving aspect ratio so huge still
/// images never OOM off-main-thread vision analyzers.
pub fn compute_bounded_dimensions(
    width: u32,
    height: u32,
    max_edge: u32,
) -> Result<(u32, u32), VisionError> {
    if width == 0 || height == 0 || max_edge == 0 {
        return Err(VisionError::InvalidImageDimensions { width, height });
    }
    let cap = max_edge.min(MAX_ANALYSIS_DIMENSION_PX);
    let longest = width.max(height);
    if longest <= cap {
        return Ok((width, height));
    }
    let scale = (cap as f64) / (longest as f64);
    let out_w = ((width as f64) * scale).round().max(1.0) as u32;
    let out_h = ((height as f64) * scale).round().max(1.0) as u32;
    Ok((out_w, out_h))
}

/// Normalizes Apple Vision (`-yaw`, mirrored eye naming) and Android ML Kit face poses into
/// one cross-platform `FacePose` convention and validates finite bounds.
pub fn normalize_face_pose(
    is_apple_vision: bool,
    yaw_deg: f32,
    pitch_deg: f32,
    roll_deg: f32,
    left_eye_open: f32,
    right_eye_open: f32,
) -> Result<FacePose, VisionError> {
    if ![yaw_deg, pitch_deg, roll_deg, left_eye_open, right_eye_open]
        .iter()
        .all(|v| v.is_finite())
        || !(0.0..=1.0).contains(&left_eye_open)
        || !(0.0..=1.0).contains(&right_eye_open)
    {
        return Err(VisionError::InvalidPose);
    }
    let yaw = if is_apple_vision { -yaw_deg } else { yaw_deg };
    Ok(FacePose {
        yaw_deg: yaw.clamp(-180.0, 180.0),
        pitch_deg: pitch_deg.clamp(-90.0, 90.0),
        roll_deg: roll_deg.clamp(-180.0, 180.0),
        left_eye_open_prob: left_eye_open,
        right_eye_open_prob: right_eye_open,
    })
}

/// Session-scoped vision analyzer supporting dynamic rotation tracking, tvOS simulator CPU
/// fallback flag, opt-in non-Latin OCR script packs, and deterministic `destroy()`.
pub struct VisionSession {
    destroyed: bool,
    rotation: FrameRotationDeg,
    cpu_only_fallback: bool,
    installed_scripts: Vec<OcrScriptPack>,
}

impl Default for VisionSession {
    fn default() -> Self {
        Self {
            destroyed: false,
            rotation: FrameRotationDeg::Deg0,
            cpu_only_fallback: false,
            installed_scripts: vec![OcrScriptPack::Latin],
        }
    }
}

impl VisionSession {
    pub fn set_cpu_only_fallback(&mut self, enabled: bool) {
        self.cpu_only_fallback = enabled;
    }

    pub fn cpu_only_fallback(&self) -> bool {
        self.cpu_only_fallback
    }

    pub fn set_rotation(&mut self, rot: FrameRotationDeg) -> Result<(), VisionError> {
        if self.destroyed {
            return Err(VisionError::Destroyed);
        }
        self.rotation = rot;
        Ok(())
    }

    pub fn rotation(&self) -> FrameRotationDeg {
        self.rotation
    }

    pub fn enable_script_pack(&mut self, pack: OcrScriptPack) -> Result<(), VisionError> {
        if self.destroyed {
            return Err(VisionError::Destroyed);
        }
        if !self.installed_scripts.contains(&pack) {
            self.installed_scripts.push(pack);
        }
        Ok(())
    }

    pub fn check_ocr_script(&self, pack: OcrScriptPack) -> Result<(), VisionError> {
        if self.destroyed {
            return Err(VisionError::Destroyed);
        }
        if !self.installed_scripts.contains(&pack) {
            return Err(VisionError::ScriptPackNotInstalled(pack));
        }
        Ok(())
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
        doc:
            "Pluggable barcode, face, and text detection over bounded downsampling and live frames."
                .into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![ShapeDecl {
            name: "BarcodeResult".into(),
            fields: vec![
                FieldDecl {
                    name: "rawValue".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(4096),
                    },
                    optional: false,
                    doc: "Decoded barcode payload.".into(),
                },
                FieldDecl {
                    name: "format".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(32),
                    },
                    optional: false,
                    doc: "Barcode symbology name.".into(),
                },
            ],
            doc: "Detected barcode.".into(),
        }],
        enums: vec![],
        slices: vec![
            SliceDecl {
                name: "barcode".into(),
                link_unit: "exact_pkg_vision_barcode".into(),
                shared_rust_core: Some("exact-pkg-vision".into()),
                host_services: vec!["image-handle".into()],
                grants: vec![],
                contributions: vec![],
                required_config_keys: vec![],
                doc: "Barcode detection slice.".into(),
            },
            SliceDecl {
                name: "face".into(),
                link_unit: "exact_pkg_vision_face".into(),
                shared_rust_core: Some("exact-pkg-vision".into()),
                host_services: vec!["image-handle".into()],
                grants: vec![],
                contributions: vec![],
                required_config_keys: vec![],
                doc: "Face landmarks and unified pose detection slice.".into(),
            },
            SliceDecl {
                name: "text".into(),
                link_unit: "exact_pkg_vision_text".into(),
                shared_rust_core: Some("exact-pkg-vision".into()),
                host_services: vec!["image-handle".into()],
                grants: vec![],
                contributions: vec![],
                required_config_keys: vec![],
                doc: "OCR text detection with opt-in non-Latin script packs.".into(),
            },
        ],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Tvos, Target::Android],
            targets: vec![
                supported(Target::Ios, "AppleVision"),
                supported(Target::Macos, "AppleVision"),
                supported(Target::Tvos, "AppleVisionCpuFallback"),
                supported(Target::Android, "AndroidMlKitVision"),
                refused(
                    Target::Web,
                    "Web vision requires an opted-in worker detector bundle.",
                ),
                refused(
                    Target::Linux,
                    "No standard desktop OS vision framework on Linux.",
                ),
                refused(
                    Target::Windows,
                    "No unified barcode/face OS vision API on Windows.",
                ),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            OperationDecl {
                name: "detectBarcodes".into(),
                slice: "barcode".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![],
                result: TypeRef::List {
                    item: Box::new(TypeRef::Named {
                        name: "BarcodeResult".into(),
                    }),
                    max_len: Some(64),
                },
                errors: vec!["InvalidImageDimensions".into()],
                resources: vec![],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Detect barcodes in a bounded-downsampled still image.".into(),
            },
            OperationDecl {
                name: "detectText".into(),
                slice: "text".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![],
                result: TypeRef::List {
                    item: Box::new(TypeRef::String {
                        max_bytes: Some(4096),
                    }),
                    max_len: Some(256),
                },
                errors: vec!["ScriptPackNotInstalled".into()],
                resources: vec![],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Recognize text blocks using enabled OCR script packs.".into(),
            },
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
pub struct VisionReducer;

impl L1Reducer for VisionReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "barcodes": [] }),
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
            if operation == "detectBarcodes" {
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(state.session["barcodes"].clone()),
                    }],
                );
            }
            if operation == "detectText" {
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!([])),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
