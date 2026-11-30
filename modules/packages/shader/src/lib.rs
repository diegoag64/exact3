//! `@exact/shader`: GPU/Core shader surface unified onto `exact-gpu-device` with
//! WGSL uniform reflection validation and zero per-platform Swift/Kotlin duplication
//! (LLP 1172.008.000 §1.1, §3.7, LLP 1185.004 D2).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const PACKAGE_ID: &str = "@exact/shader";
pub const MAX_UNIFORM_BYTES: usize = 65_536;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShaderProgramSpec {
    pub entry_point: String,
    pub wgsl_source: String,
    pub uniform_byte_size: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShaderError {
    EmptySource,
    MissingEntryPoint(String),
    UniformBufferTooLarge(usize),
    UnalignedUniformSize(usize),
}

/// Validates a WGSL fragment/compute shader descriptor for `exact-gpu-device`: checks
/// entry point presence and 16-byte uniform buffer alignment required by Metal/Vulkan/WebGPU.
pub fn validate_shader_program(spec: &ShaderProgramSpec) -> Result<(), ShaderError> {
    if spec.wgsl_source.trim().is_empty() {
        return Err(ShaderError::EmptySource);
    }
    let marker = format!("fn {}(", spec.entry_point);
    if spec.entry_point.trim().is_empty() || !spec.wgsl_source.contains(&marker) {
        return Err(ShaderError::MissingEntryPoint(spec.entry_point.clone()));
    }
    if spec.uniform_byte_size > MAX_UNIFORM_BYTES {
        return Err(ShaderError::UniformBufferTooLarge(spec.uniform_byte_size));
    }
    if !spec.uniform_byte_size.is_multiple_of(16) {
        return Err(ShaderError::UnalignedUniformSize(spec.uniform_byte_size));
    }
    Ok(())
}

/// Dirty-tracking shader uniform state separating pipeline creation from resize events.
#[derive(Default)]
pub struct ShaderUniformState {
    values: BTreeMap<String, Vec<f32>>,
    dirty_version: u64,
    pipeline_generations: u64,
}

impl ShaderUniformState {
    pub fn compile_pipeline(&mut self, spec: &ShaderProgramSpec) -> Result<u64, ShaderError> {
        validate_shader_program(spec)?;
        self.pipeline_generations += 1;
        Ok(self.pipeline_generations)
    }

    pub fn set_uniform(&mut self, name: &str, vals: Vec<f32>) -> bool {
        if self.values.get(name) == Some(&vals) {
            return false;
        }
        self.values.insert(name.into(), vals);
        self.dirty_version += 1;
        true
    }

    pub fn dirty_version(&self) -> u64 {
        self.dirty_version
    }

    pub fn pipeline_generations(&self) -> u64 {
        self.pipeline_generations
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Cross-platform WGSL shader GPU surface unified onto exact-gpu-device (LLP 1185.004 D2)."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "surface".into(),
            link_unit: "exact_pkg_shader_surface".into(),
            shared_rust_core: Some("exact-pkg-shader".into()),
            host_services: vec!["exact-gpu-device".into()],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Unified GPU shader surface view over exact-gpu-device.".into(),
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
                    binding: Some("ExactGpuDeviceShader".into()),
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
            name: "ShaderView".into(),
            slice: "surface".into(),
            props: vec![FieldDecl {
                name: "entryPoint".into(),
                ty: TypeRef::String {
                    max_bytes: Some(128),
                },
                optional: false,
                doc: "WGSL fragment entry point name.".into(),
            }],
            commands: vec![],
            events: vec![],
            grants: vec![],
            doc: "GPU-rendered WGSL shader element.".into(),
        }],
        activation_roots: vec![],
    }
}
