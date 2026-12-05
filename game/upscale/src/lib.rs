//! Opt-in temporal upscaling contract, motion vectors, multi-backend conventions,
//! and portable WGSL TAAU compute pass (LLP 1183.028).
//!
//! Games that do not opt into temporal upscaling do not depend on this crate and
//! link zero bytes of upscaling code (LLP 1183 D0, D10).

#![forbid(unsafe_code)]

mod config;
mod jitter;
mod motion;
mod taau;

pub use config::{
    HistoryDecision, HistoryTracker, QualityPreset, RenderGraphStage, ResolvedScale, UpscaleConfig,
    UpscaleError, MAX_DIMENSION, RENDER_GRAPH_ORDER,
};
pub use jitter::{apply_jitter, halton, halton_jitter_px, jitter_ndc, phase_count, JitterFrame};
pub use motion::{
    compute_motion_vector_for_backend, compute_motion_vector_uv, compute_sky_motion_vector_uv,
    invert_mat4, ndc_to_uv, project_clip, same_tick_frame_poses, uv_to_ndc, BackendConventions,
    MotionBackend, MotionInput, UpscaleDispatch, UpscalerBackend, BEHIND_CAMERA_MV_SENTINEL,
};
pub use taau::{
    TaauFrameBindings, TaauParams, TaauPass, TaauPipelineHandles, TAAU_ENTRY, TAAU_SHADER,
    TAAU_WORKGROUP_SIZE,
};
