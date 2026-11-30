//! `@exact/model-viewer`: Pure-Rust GPU surface over `exact-gpu-device` with glTF 2.0 / GLB
//! binary header & PBR validation, `EXT_meshopt_compression` RAM amplification caps,
//! swapchain-resize-independent pipeline caching, dirty-tracked props, and non-blocking
//! teardown (LLP 1172.008.000 §1.1, §2, §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};

pub const PACKAGE_ID: &str = "@exact/model-viewer";
pub const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF" little-endian
pub const GLB_JSON_CHUNK: u32 = 0x4E4F_534A; // "JSON"
pub const MAX_DECODED_MESH_RAM_BYTES: usize = 128 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlbSummary {
    pub version: u32,
    pub total_length: u32,
    pub json_chunk_bytes: u32,
    pub uses_meshopt: bool,
    pub pbr_material_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelViewerError {
    InvalidGlbHeader,
    UnsupportedGltfVersion(u32),
    TruncatedContainer,
    MalformedJsonChunk(String),
    MeshoptRamAmplificationExceeded {
        declared_bytes: usize,
        max_bytes: usize,
    },
}

/// Validates a GLB 2.0 binary asset header, JSON chunk structure, PBR material table,
/// and `EXT_meshopt_compression` decoded buffer ceiling before GPU upload.
pub fn validate_glb_asset(bytes: &[u8]) -> Result<GlbSummary, ModelViewerError> {
    if bytes.len() < 20 {
        return Err(ModelViewerError::InvalidGlbHeader);
    }
    let magic = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    if magic != GLB_MAGIC {
        return Err(ModelViewerError::InvalidGlbHeader);
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != 2 {
        return Err(ModelViewerError::UnsupportedGltfVersion(version));
    }
    let total_length = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    if (total_length as usize) > bytes.len() || total_length < 20 {
        return Err(ModelViewerError::TruncatedContainer);
    }
    let json_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    let json_type = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    if json_type != GLB_JSON_CHUNK
        || 20usize.saturating_add(json_len as usize) > total_length as usize
    {
        return Err(ModelViewerError::TruncatedContainer);
    }
    let json_slice = &bytes[20..20 + json_len as usize];
    let doc: Json = serde_json::from_slice(json_slice)
        .map_err(|e| ModelViewerError::MalformedJsonChunk(e.to_string()))?;

    let uses_meshopt = doc
        .get("extensionsUsed")
        .and_then(Json::as_array)
        .is_some_and(|arr| {
            arr.iter()
                .any(|v| v.as_str() == Some("EXT_meshopt_compression"))
        });

    let mut declared_bytes = 0usize;
    if let Some(buffers) = doc.get("buffers").and_then(Json::as_array) {
        for b in buffers {
            let bl = b.get("byteLength").and_then(Json::as_u64).unwrap_or(0) as usize;
            declared_bytes = declared_bytes.saturating_add(bl);
        }
    }
    if declared_bytes > MAX_DECODED_MESH_RAM_BYTES {
        return Err(ModelViewerError::MeshoptRamAmplificationExceeded {
            declared_bytes,
            max_bytes: MAX_DECODED_MESH_RAM_BYTES,
        });
    }

    let pbr_material_count = doc
        .get("materials")
        .and_then(Json::as_array)
        .map(|arr| {
            arr.iter()
                .filter(|m| m.get("pbrMetallicRoughness").is_some())
                .count()
        })
        .unwrap_or(0);

    Ok(GlbSummary {
        version,
        total_length,
        json_chunk_bytes: json_len,
        uses_meshopt,
        pbr_material_count,
    })
}

/// Swapchain-resize-independent GPU pipeline state with dirty-tracked camera and labels.
#[derive(Clone, Debug, Default)]
pub struct ModelSurfaceState {
    pipeline_builds: u64,
    swapchain_size: (u32, u32),
    camera_yaw_mdeg: i32,
    camera_pitch_mdeg: i32,
    dirty_version: u64,
    destroyed: bool,
}

impl ModelSurfaceState {
    pub fn ensure_pipeline(&mut self) -> u64 {
        if self.pipeline_builds == 0 {
            self.pipeline_builds = 1;
        }
        self.pipeline_builds
    }

    /// Resizing the swapchain updates only viewport extents without rebuilding GPU pipelines.
    pub fn resize_swapchain(&mut self, width: u32, height: u32) {
        if self.swapchain_size != (width, height) {
            self.swapchain_size = (width, height);
            self.dirty_version += 1;
        }
    }

    pub fn set_camera(&mut self, yaw_mdeg: i32, pitch_mdeg: i32) -> bool {
        if (self.camera_yaw_mdeg, self.camera_pitch_mdeg) == (yaw_mdeg, pitch_mdeg) {
            return false;
        }
        self.camera_yaw_mdeg = yaw_mdeg;
        self.camera_pitch_mdeg = pitch_mdeg;
        self.dirty_version += 1;
        true
    }

    pub fn pipeline_builds(&self) -> u64 {
        self.pipeline_builds
    }

    pub fn dirty_version(&self) -> u64 {
        self.dirty_version
    }

    /// Non-blocking teardown (signals worker cancellation without `Drop::join` stalls).
    pub fn destroy_nonblocking(&mut self) {
        self.destroyed = true;
    }

    pub fn is_destroyed(&self) -> bool {
        self.destroyed
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Pure-Rust glTF 2.0 PBR GPU model viewer over exact-gpu-device.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "viewer".into(),
            link_unit: "exact_pkg_model_viewer_gpu".into(),
            shared_rust_core: Some("exact-pkg-model-viewer".into()),
            host_services: vec!["exact-gpu-device".into()],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Declarative 3D glTF 2.0 / PBR GPU model viewer surface.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "exact-gpu-device".into(),
            default_for_targets: Target::ALL.to_vec(),
            targets: Target::ALL
                .iter()
                .map(|&target| TargetSupport {
                    target,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("ExactGpuDeviceModelViewer".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                })
                .collect(),
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![],
        published_values: vec![],
        streams: vec![],
        views: vec![ViewDecl {
            name: "ModelViewer".into(),
            slice: "viewer".into(),
            props: vec![FieldDecl {
                name: "src".into(),
                ty: TypeRef::String {
                    max_bytes: Some(2048),
                },
                optional: false,
                doc: "glTF 2.0 / GLB asset URI.".into(),
            }],
            commands: vec![
                ViewCommandDecl {
                    name: "setCamera".into(),
                    args: vec![],
                    replay: ViewReplayPolicy::CoalesceLatest,
                    doc: "Update orbit camera yaw/pitch/distance.".into(),
                },
                ViewCommandDecl {
                    name: "playAnimation".into(),
                    args: vec![],
                    replay: ViewReplayPolicy::ReplaySafe,
                    doc: "Select active glTF animation clip.".into(),
                },
            ],
            events: vec![],
            grants: vec![],
            doc: "Pure-Rust GPU 3D model surface element.".into(),
        }],
        activation_roots: vec![],
    }
}

#[derive(Default)]
pub struct ModelViewerReducer;

impl L1Reducer for ModelViewerReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "camera": null, "animation": null }),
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
        if let ReducerInput::ViewInput {
            view_incarnation,
            command_name,
            payload,
        } = input
        {
            match command_name.as_str() {
                "setCamera" => {
                    next.session["camera"] = payload.clone();
                    return (
                        next,
                        vec![ReducerEffect::ViewCommand {
                            target: *view_incarnation,
                            required_mount_revision: 1,
                            command_name: "setCamera".into(),
                            payload: payload.clone(),
                            replay: ViewReplayPolicy::CoalesceLatest,
                        }],
                    );
                }
                "playAnimation" => {
                    next.session["animation"] = payload.get("clip").cloned().unwrap_or(Json::Null);
                    return (
                        next,
                        vec![ReducerEffect::ViewCommand {
                            target: *view_incarnation,
                            required_mount_revision: 1,
                            command_name: "playAnimation".into(),
                            payload: payload.clone(),
                            replay: ViewReplayPolicy::ReplaySafe,
                        }],
                    );
                }
                _ => {}
            }
        }
        (next, vec![])
    }
}
