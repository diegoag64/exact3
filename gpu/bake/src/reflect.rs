use exact_gpu_device::{
    BindingKind, ShaderBindingReflection, ShaderEntryReflection, ShaderKey, ShaderReflection,
    Stages, VertexFormat, VertexLayout,
};
use exact_gpu_manifest::sha256;
use naga::{
    AddressSpace, Binding, ImageClass, ImageDimension, Module, ScalarKind, ShaderStage,
    StorageAccess, TypeInner,
    proc::Layouter,
    valid::{Capabilities, ModuleInfo, ValidationFlags, Validator},
};
use std::collections::BTreeMap;

pub(crate) const TRANSLATOR: &str = "naga-30.0.2";

pub(crate) struct Shader {
    pub module: Module,
    pub info: ModuleInfo,
    pub reflection: ShaderReflection,
}

impl Shader {
    pub fn parse(wgsl: &str) -> Result<Self, String> {
        let module = naga::front::wgsl::parse_str(wgsl).map_err(|e| e.emit_to_string(wgsl))?;
        if let Some((_, constant)) = module.overrides.iter().next() {
            return Err(format!(
                "WGSL override {} is unsupported until pipeline constants are recorded",
                constant.name.as_deref().unwrap_or("<unnamed>")
            ));
        }
        let info = Validator::new(ValidationFlags::all(), Capabilities::all())
            .validate(&module)
            .map_err(|e| e.emit_to_string(wgsl))?;
        let mut layout = Layouter::default();
        layout.update(module.to_ctx()).map_err(|e| e.to_string())?;
        let mut entries = Vec::new();
        for (i, ep) in module.entry_points.iter().enumerate() {
            let stage = match ep.stage {
                ShaderStage::Vertex => Stages::Vertex,
                ShaderStage::Fragment => Stages::Fragment,
                _ => continue,
            };
            let usage = info.get_entry_point(i);
            let mut bindings = Vec::new();
            for (h, var) in module.global_variables.iter() {
                let Some(br) = var.binding else { continue };
                if usage[h].is_empty() {
                    continue;
                }
                let (kind, min_binding_size) =
                    binding_kind(var.space, &module.types[var.ty].inner, layout[var.ty].size)
                        .ok_or_else(|| {
                            format!(
                                "{}: unsupported resource at group {} binding {}: {:?} {:?}; use a manifest binding kind",
                                ep.name, br.group, br.binding, var.space, module.types[var.ty].inner
                            )
                        })?;
                bindings.push(ShaderBindingReflection {
                    group: br.group,
                    binding: br.binding,
                    visibility: stage,
                    kind,
                    min_binding_size,
                });
            }
            bindings.sort_by_key(|b| (b.group, b.binding));
            let mut vertex_inputs = Vec::new();
            if stage == Stages::Vertex {
                let mut input = |binding: &Option<Binding>| {
                    if let Some(Binding::Location { location, .. }) = binding {
                        vertex_inputs.push(*location);
                    }
                };
                for arg in &ep.function.arguments {
                    input(&arg.binding);
                    if let TypeInner::Struct { members, .. } = &module.types[arg.ty].inner {
                        for member in members {
                            input(&member.binding);
                        }
                    }
                }
                vertex_inputs.sort_unstable();
                vertex_inputs.dedup();
            }
            entries.push(ShaderEntryReflection {
                name: ep.name.clone(),
                stage,
                bindings,
                vertex_inputs,
            });
        }
        let key = ShaderKey(sha256(
            &[
                b"exact-gpu-shader-v1\0",
                TRANSLATOR.as_bytes(),
                b"\0",
                wgsl.as_bytes(),
            ]
            .concat(),
        ));
        Ok(Self {
            module,
            info,
            reflection: ShaderReflection { key, entries },
        })
    }
}

pub(crate) fn binding_kind(
    space: AddressSpace,
    ty: &TypeInner,
    size: u32,
) -> Option<(BindingKind, u64)> {
    use BindingKind::*;
    Some(match (space, ty) {
        (AddressSpace::Uniform, _) => (Uniform, size.into()),
        (AddressSpace::Storage { access }, _) if access == StorageAccess::LOAD => {
            (StorageRead, size.into())
        }
        (
            AddressSpace::Handle,
            TypeInner::Image {
                dim: ImageDimension::D2,
                arrayed,
                class:
                    ImageClass::Sampled {
                        kind: ScalarKind::Float,
                        multi: false,
                    },
            },
        ) => (if *arrayed { TextureArray } else { Texture }, 0),
        (
            AddressSpace::Handle,
            TypeInner::Image {
                dim: ImageDimension::D2,
                arrayed: false,
                class: ImageClass::Depth { multi: false },
            },
        ) => (DepthTexture, 0),
        (AddressSpace::Handle, TypeInner::Sampler { comparison }) => (
            if *comparison {
                ComparisonSampler
            } else {
                Sampler
            },
            0,
        ),
        _ => return None,
    })
}

pub fn reflect_wgsl(wgsl: &str) -> Result<(ShaderKey, ShaderReflection), String> {
    let reflection = Shader::parse(wgsl)?.reflection;
    Ok((reflection.key, reflection))
}

pub fn shader_key(wgsl: &str) -> Result<ShaderKey, String> {
    Ok(reflect_wgsl(wgsl)?.0)
}

/// Refuses a layout whose attribute at a location a vertex entry reads has another numeric
/// type than that input, before the layout is sealed with the shader. Both bakes apply it,
/// so a layout either platform accepts serves the same vertex entries on each.
pub(crate) fn vertex_types(module: &Module, layouts: &[&[VertexLayout]]) -> Result<(), String> {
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
        // Exhaustive, so an appended format is classified before it is accepted.
        let format = match attribute.format {
            VertexFormat::Uint32 => ScalarKind::Uint,
            VertexFormat::Float32
            | VertexFormat::Float32x2
            | VertexFormat::Float32x3
            | VertexFormat::Float32x4
            | VertexFormat::Unorm8x4 => ScalarKind::Float,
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
