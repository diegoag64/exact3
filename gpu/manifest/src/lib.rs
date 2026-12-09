//! The Metal library registration record (LLP 1187 D2 and D3).
#![forbid(unsafe_code)]
use exact_gpu_device::{
    BindingKind, ShaderEntryReflection, ShaderKey, ShaderReflection, Stages, VertexLayout,
};

pub const MANIFEST_VERSION: u32 = 5;
pub const SIZES_BUFFER_SLOT: u8 = 30;
pub const BUFFER_LIMIT: u8 = 31;
pub const TEXTURE_LIMIT: u8 = 31;
pub const SAMPLER_LIMIT: u8 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetalTarget {
    MacOs,
    Ios,
    IosSimulator,
    Tvos,
    TvosSimulator,
    VisionOs,
    VisionOsSimulator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetalMathMode {
    DefaultFast,
    Safe,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetalAbi {
    pub manifest_version: u32,
    pub target: MetalTarget,
    pub min_os: String,
    pub msl_version: (u8, u8),
    pub math_mode: MetalMathMode,
    pub preserve_invariance: bool,
    pub bounds_check_policy: String,
    pub translator_version: String,
    pub compiler_version: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetalBindingSlot {
    pub group: u32,
    pub binding: u32,
    pub stage: Stages,
    pub buffer: Option<u8>,
    pub texture: Option<u8>,
    pub sampler: Option<u8>,
    pub binding_array_size: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetalStageSlots {
    pub entry_wgsl: String,
    pub entry_msl: String,
    pub stage: Stages,
    pub bindings: Vec<MetalBindingSlot>,
    pub vertex_buffer_slots: Vec<u8>,
    pub sizes_buffer_slot: Option<u8>,
    /// Naga 30.0.2 emits one packed uint for every module global with a runtime
    /// array, in declaration order, then one per vertex mapping in layout order.
    /// Each word is the effective bound byte length. An unused field is zero.
    /// Each item names the Metal buffer slot supplying that word for this entry.
    pub sizes_buffer_fields: Vec<Option<u8>>,
    pub needs_sizes_buffer: bool,
    pub has_vertex_pulling: bool,
    /// Largest occupied index in each namespace, or zero for an empty namespace.
    pub max_buffer_slot: u8,
    pub max_texture_slot: u8,
    pub max_sampler_slot: u8,
    /// Compute workgroup size `[x, y, z]` (`[0, 0, 0]` for non-compute stages).
    pub workgroup_size: [u32; 3],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BakedMetalVariant {
    pub key: ShaderKey,
    pub vertex_layouts_hash: [u8; 32],
    /// The layouts the digest names. They decide which vertex entries the record holds.
    pub vertex_layouts: Vec<VertexLayout>,
    pub abi: MetalAbi,
    pub reflection: ShaderReflection,
    pub stages: Vec<MetalStageSlots>,
    pub manifest_sha256: [u8; 32],
    /// One library for each stage, in the stages' order, holding that entry's function and
    /// no other. A
    /// translation of several vertex entries that pull vertices declares each pulled
    /// buffer's type once for each of them, and the Metal linker refuses AIR modules that
    /// define the same helper function, so each entry is translated and compiled alone.
    pub libraries: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceShaderEntry {
    pub key: ShaderKey,
    pub wgsl: String,
    pub reflection: ShaderReflection,
}

/// Whether a bind-group layout entry of `layout_kind` satisfies a shader reflection's
/// `reflected_kind`. Exact matches always pass; a shader that only performs non-filtering
/// operations (`TextureUnfilterable`) accepts either `TextureUnfilterable` or `Texture` in
/// the bind-group layout, while a shader that filters (`Texture`) requires `Texture`.
pub fn binding_kind_compatible(layout_kind: BindingKind, reflected_kind: BindingKind) -> bool {
    layout_kind == reflected_kind
        || (reflected_kind == BindingKind::TextureUnfilterable
            && layout_kind == BindingKind::Texture)
}

/// Whether a pipeline over `layouts` may name `entry`: a fragment entry always, a vertex
/// entry when the layouts supply every location it reads. The bake, the verifier and the
/// executor's preflight decide this here and nowhere else (LLP 1187 D3). The numeric kind
/// of each supplied location is held to the entry's input by the bake, which refuses the
/// layouts otherwise; the reflection records locations only.
pub fn serves(entry: &ShaderEntryReflection, layouts: &[VertexLayout]) -> bool {
    entry.stage != Stages::Vertex
        || entry.vertex_inputs.iter().all(|location| {
            layouts
                .iter()
                .flat_map(|l| &l.attributes)
                .any(|a| a.location == *location)
        })
}

/// A stage a record holds, with its reflected entry and the index of its library in
/// `libraries` (and in whatever registration loaded from them).
pub struct MetalStage<'a> {
    pub entry: &'a ShaderEntryReflection,
    pub slots: &'a MetalStageSlots,
    pub library: usize,
}

impl BakedMetalVariant {
    /// The stage a pipeline names, or `None` when the record holds no such entry: it is not
    /// in the reflection, or its layouts do not serve it.
    pub fn stage(&self, name: &[u8], stage: Stages) -> Option<MetalStage<'_>> {
        let library = self
            .stages
            .iter()
            .position(|s| s.stage == stage && s.entry_wgsl.as_bytes() == name)?;
        let entry = self
            .reflection
            .entries
            .iter()
            .find(|e| e.stage == stage && e.name.as_bytes() == name)?;
        Some(MetalStage {
            entry,
            slots: &self.stages[library],
            library,
        })
    }
}

mod file;
mod hash;
mod library;
pub use file::{
    decode_dxil_manifest, decode_metal_manifest, decode_vulkan_manifest, encode_dxil_manifest,
    encode_metal_manifest, encode_vulkan_manifest,
};
mod verify;
pub use hash::{SHADER_TRANSLATOR, sha256, shader_text_key, vertex_layouts_digest};

#[cfg(test)]
mod tests;

pub mod dxil;
pub mod vulkan;
