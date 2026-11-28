//! Build-time shader translation and recording rewrite (LLP 1187 D3).
#![forbid(unsafe_code)]
mod reflect;
mod rewrite;
pub use reflect::{reflect_wgsl, shader_key};
pub use rewrite::{RewrittenRecording, rewrite_frames, rewrite_frames_source_only};

mod compiler;
mod metal;
pub use metal::{MetalTranslation, bake_metal, translate_metal};

#[cfg(test)]
mod tests;

#[cfg(feature = "vulkan")]
mod vulkan;
#[cfg(feature = "vulkan")]
pub use vulkan::{SpirvValidator, bake_vulkan};

mod game;
pub use game::{GameShaderLedger, GameTarget, ShaderRequest, bake_game};
