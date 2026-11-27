use crate::reflect::Shader;
use exact_gpu_device::{VertexFormat, VertexLayout};
use exact_gpu_manifest::{
    vertex_layouts_digest,
    vulkan::{BakedVulkanShader, ScalarKind, StageInterface, Varying},
};
use naga::{
    back::spv::{self, BindingInfo, Capability, WriterFlags},
    proc::{BoundsCheckPolicies, BoundsCheckPolicy},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub struct SpirvValidator(PathBuf);

impl SpirvValidator {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let result = Command::new(path)
            .arg("--version")
            .output()
            .map_err(|err| {
                format!("cannot run spirv-val: {err}; fix: install the pinned SPIRV-Tools 2025.1")
            })?;
        if !result.status.success() || !result.stdout.starts_with(b"SPIRV-Tools v2025.1 ") {
            return Err("SPIR-V validator version mismatch; fix: use SPIRV-Tools 2025.1".into());
        }
        Ok(Self(path.into()))
    }

    fn validate(&self, words: &[u32]) -> Result<(), String> {
        let mut child = Command::new(&self.0)
            .args(["--target-env", "vulkan1.1", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot run spirv-val: {e}"))?;
        let bytes: Vec<_> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let write = child.stdin.take().expect("piped stdin").write_all(&bytes);
        let output = child
            .wait_with_output()
            .map_err(|e| format!("spirv-val: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "spirv-val rejected the shader: {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        write.map_err(|e| format!("cannot send SPIR-V to spirv-val: {e}"))
    }
}

/// Refuses a layout whose attribute at a location a vertex entry reads has another numeric
/// type than that input, before the layout is sealed with the shader.
fn vertex_types(module: &naga::Module, layouts: &[&[VertexLayout]]) -> Result<(), String> {
    use naga::{Binding, ScalarKind, ShaderStage, TypeInner};
    let kind = |ty: naga::Handle<naga::Type>| match module.types[ty].inner {
        TypeInner::Scalar(s) | TypeInner::Vector { scalar: s, .. } => Some(s.kind),
        _ => None,
    };
    let mut inputs = BTreeMap::new();
    for ep in module
        .entry_points
        .iter()
        .filter(|e| e.stage == ShaderStage::Vertex)
    {
        let mut add = |binding: &Option<Binding>, ty| {
            if let Some(Binding::Location { location, .. }) = binding {
                inputs.insert((ep.name.clone(), *location), kind(ty));
            }
        };
        for arg in &ep.function.arguments {
            add(&arg.binding, arg.ty);
            if let TypeInner::Struct { members, .. } = &module.types[arg.ty].inner {
                for member in members {
                    add(&member.binding, member.ty);
                }
            }
        }
    }
    for attribute in layouts
        .iter()
        .flat_map(|l| l.iter())
        .flat_map(|v| &v.attributes)
    {
        let format = match attribute.format {
            VertexFormat::Uint32 => ScalarKind::Uint,
            _ => ScalarKind::Float,
        };
        for ((entry, location), input) in &inputs {
            if *location == attribute.location && *input != Some(format) {
                return Err(format!(
                    "vertex attribute {:?} at location {location} disagrees with entry {entry}'s input {input:?}; fix: match the attribute format to the shader input",
                    attribute.format
                ));
            }
        }
    }
    Ok(())
}

/// Each entry point's user-defined inputs and outputs between stages, from its arguments and
/// result, with struct members flattened.
fn interfaces(module: &naga::Module) -> Result<Vec<StageInterface>, String> {
    use naga::{Binding, ShaderStage, TypeInner};
    let varying = |binding: &Option<Binding>, ty: naga::Handle<naga::Type>, out: &mut Vec<_>| {
        let Some(Binding::Location { location, .. }) = binding else {
            return Ok(());
        };
        let (scalar, components) = match module.types[ty].inner {
            TypeInner::Scalar(s) => (s, 1),
            TypeInner::Vector { scalar, size } => (scalar, size as u32),
            _ => {
                return Err(format!(
                    "unsupported stage interface type at location {location}"
                ));
            }
        };
        let kind = match scalar.kind {
            naga::ScalarKind::Float => ScalarKind::Float,
            naga::ScalarKind::Sint => ScalarKind::Sint,
            naga::ScalarKind::Uint => ScalarKind::Uint,
            _ => {
                return Err(format!(
                    "unsupported stage interface kind at location {location}"
                ));
            }
        };
        out.push(Varying {
            location: *location,
            kind,
            components,
        });
        Ok(())
    };
    let flatten = |binding: &Option<Binding>, ty, out: &mut Vec<_>| -> Result<(), String> {
        if let TypeInner::Struct { members, .. } = &module.types[ty].inner {
            for m in members {
                varying(&m.binding, m.ty, out)?;
            }
            Ok(())
        } else {
            varying(binding, ty, out)
        }
    };
    let mut all = Vec::new();
    for ep in &module.entry_points {
        let mut interface = StageInterface::default();
        if ep.stage == ShaderStage::Fragment {
            for arg in &ep.function.arguments {
                flatten(&arg.binding, arg.ty, &mut interface.inputs)?;
            }
        }
        if let Some(result) = &ep.function.result {
            flatten(&result.binding, result.ty, &mut interface.outputs)?;
        }
        interface.inputs.sort();
        interface.outputs.sort();
        all.push(interface);
    }
    Ok(all)
}

/// Bakes a module for each entry point, holding that entry point alone, and binds them to the
/// vertex layouts that may use them. `BakedVulkanShader::modules` says why.
pub fn bake_vulkan(
    wgsl: &str,
    layouts: &[&[VertexLayout]],
    validator: &SpirvValidator,
) -> Result<BakedVulkanShader, String> {
    let shader = Shader::parse(wgsl)?;
    if shader.reflection.entries.len() != shader.module.entry_points.len()
        || shader.reflection.entries.is_empty()
    {
        return Err(
            "Vulkan bake requires vertex or fragment entries; fix: use render shaders".into(),
        );
    }
    vertex_types(&shader.module, layouts)?;
    let restrict = BoundsCheckPolicy::Restrict;
    let options = spv::Options {
        lang_version: (1, 3),
        flags: WriterFlags::FORCE_POINT_SIZE,
        fake_missing_bindings: false,
        binding_map: shader
            .module
            .global_variables
            .iter()
            .filter_map(|(_, v)| {
                let b = v.binding?;
                Some((
                    b,
                    BindingInfo {
                        descriptor_set: b.group,
                        binding: b.binding,
                        binding_array_size: None,
                    },
                ))
            })
            .collect(),
        capabilities: Some(
            [
                Capability::Shader,
                Capability::ImageQuery,
                Capability::DerivativeControl,
                Capability::Sampled1D,
                Capability::Image1D,
            ]
            .into_iter()
            .collect(),
        ),
        bounds_check_policies: BoundsCheckPolicies {
            index: restrict,
            buffer: restrict,
            image_load: restrict,
            binding_array: restrict,
        },
        use_storage_input_output_16: false,
        ..Default::default()
    };
    let mut modules = Vec::new();
    for entry in &shader.module.entry_points {
        let pipeline = spv::PipelineOptions {
            shader_stage: entry.stage,
            entry_point: entry.name.clone(),
        };
        let words = spv::write_vec(&shader.module, &shader.info, &options, Some(&pipeline))
            .map_err(|e| format!("Vulkan shader translation of {}: {e}", entry.name))?;
        validator.validate(&words)?;
        modules.push(words);
    }
    let mut artifact = BakedVulkanShader {
        reflection: shader.reflection,
        vertex_layouts: layouts
            .iter()
            .map(|layout| vertex_layouts_digest(layout))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        manifest_sha256: [0; 32],
        interfaces: interfaces(&shader.module)?,
        modules,
    };
    artifact.manifest_sha256 = artifact.digest();
    artifact.verify()?;
    Ok(artifact)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHADER: &str = "@vertex fn vs() -> @builtin(position) vec4f { return vec4f(0.); }";

    #[test]
    #[ignore = "requires the pinned SPIR-V validator"]
    fn vulkan_bake_passes_the_pinned_validator() {
        let validator = SpirvValidator::open(
            std::env::var_os("EXACT_SPIRV_VAL").unwrap_or_else(|| "spirv-val".into()),
        )
        .unwrap();
        let artifact = bake_vulkan(SHADER, &[&[]], &validator).unwrap();
        assert_eq!(artifact.modules[0][1], 0x0001_0300);
        artifact.verify().unwrap();
        // Verification admits each module only with its one reflected entry point.
        let two =
            format!("{SHADER} @fragment fn fs() -> @location(0) vec4f {{ return vec4f(1.); }}");
        let artifact = bake_vulkan(&two, &[&[]], &validator).unwrap();
        assert_eq!(artifact.modules.len(), 2);
        artifact.verify().unwrap();
    }

    #[test]
    fn a_vertex_layout_whose_types_disagree_with_the_shader_is_refused() {
        use exact_gpu_device::{VertexAttribute, VertexStep};
        let wgsl = "@vertex fn vs(@location(0) i: u32, @location(1) p: vec2f) -> @builtin(position) vec4f { return vec4f(p, f32(i), 1.); }";
        let module = Shader::parse(wgsl).unwrap().module;
        let layout = |first| {
            vec![VertexLayout {
                stride: 12,
                step: VertexStep::Vertex,
                attributes: vec![
                    VertexAttribute {
                        format: first,
                        offset: 0,
                        location: 0,
                    },
                    VertexAttribute {
                        format: VertexFormat::Float32x2,
                        offset: 4,
                        location: 1,
                    },
                ],
            }]
        };
        vertex_types(&module, &[&layout(VertexFormat::Uint32)]).unwrap();
        let error = vertex_types(&module, &[&layout(VertexFormat::Float32)]).unwrap_err();
        assert!(error.contains("disagrees"), "{error}");
    }

    #[test]
    #[ignore = "requires the pinned SPIR-V validator"]
    fn seeded_vulkan_spirv_instruction_is_refused() {
        let validator = SpirvValidator::open(
            std::env::var_os("EXACT_SPIRV_VAL").unwrap_or_else(|| "spirv-val".into()),
        )
        .unwrap();
        let mut artifact = bake_vulkan(SHADER, &[&[]], &validator).unwrap();
        artifact.modules[0][5] &= 0xffff;
        let error = validator.validate(&artifact.modules[0]).unwrap_err();
        assert!(error.contains("word count"), "{error}");
    }
}
