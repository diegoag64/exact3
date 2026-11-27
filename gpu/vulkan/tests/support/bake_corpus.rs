//! Bakes the parity fixtures' shaders when the test executable is compiled.
#[path = "fixtures.rs"]
mod fixtures;
#[path = "generated_frames.rs"]
mod generated_frames;

pub fn main() {
    use exact_gpu_bake::{SpirvValidator, bake_vulkan};
    use exact_gpu_device::*;
    use exact_gpu_painter::{PAINTER_WGSL, vertex_layout};
    use std::{collections::BTreeMap, fmt::Write, path::PathBuf};

    for path in [
        "tests/support/fixtures.rs",
        "tests/support/generated_frames.rs",
        "tests/support/bake_corpus.rs",
        "../wgpu/tests/fixtures/arrays.rs",
        "../wgpu/tests/fixtures/render_modes.rs",
        "../wgpu/tests/fixtures/packed_upload.rs",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    println!("cargo:rerun-if-env-changed=EXACT_SPIRV_VAL");
    let validator_path = std::env::var_os("EXACT_SPIRV_VAL").unwrap_or_else(|| "spirv-val".into());
    let validator_path = std::fs::canonicalize(&validator_path).unwrap_or_else(|_| {
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .map(|p| p.join(&validator_path))
            .find(|p| p.is_file())
            .unwrap_or_else(|| panic!("provide the pinned validator with EXACT_SPIRV_VAL"))
    });
    println!("cargo:rerun-if-changed={}", validator_path.display());
    let tool = SpirvValidator::open(validator_path).unwrap();

    let mut shaders = BTreeMap::<String, Vec<Vec<VertexLayout>>>::new();
    shaders.insert(PAINTER_WGSL.into(), vec![vec![vertex_layout()]]);
    let generated = fixtures::Case {
        name: "generated",
        bytes: 0,
        capabilities: Capabilities::default(),
        frames: generated_frames::sequence(1),
    };
    for fixture in fixtures::cases().into_iter().chain([generated]) {
        // Build and replay use the same fixtures. The runtime opens only this baked index.
        let _ = (fixture.name, fixture.bytes, fixture.capabilities);
        let mut handles = BTreeMap::new();
        for frame in &fixture.frames {
            for command in &frame.commands {
                match command {
                    Command::CreateShaderModule(handle, source, _) => {
                        let text = std::str::from_utf8(arena(frame, *source).unwrap()).unwrap();
                        handles.insert(*handle, text);
                    }
                    Command::CreateRenderPipeline(_, desc) => {
                        let text = handles[&desc.shader];
                        shaders
                            .entry(text.into())
                            .or_default()
                            .push(desc.vertices.clone());
                    }
                    _ => {}
                }
            }
        }
    }
    let mut generated =
        String::from("fn baked() -> Vec<(&'static str, BakedVulkanShader)> { vec![\n");
    for (wgsl, layouts) in shaders {
        let layout_refs: Vec<_> = layouts.iter().map(Vec::as_slice).collect();
        let shader = bake_vulkan(&wgsl, &layout_refs, &tool)
            .unwrap_or_else(|error| panic!("cannot bake parity fixture: {error}\n{wgsl}"));
        writeln!(generated, "({wgsl:?}, BakedVulkanShader {{").unwrap();
        writeln!(generated, "words: vec!{:?},", shader.words).unwrap();
        writeln!(generated, "manifest_sha256: {:?},", shader.manifest_sha256).unwrap();
        writeln!(
            generated,
            "vertex_layouts: vec!{:?},",
            shader.vertex_layouts
        )
        .unwrap();
        writeln!(
            generated,
            "reflection: ShaderReflection {{ key: {:?}, entries: vec![",
            shader.reflection.key
        )
        .unwrap();
        for entry in &shader.reflection.entries {
            writeln!(generated, "ShaderEntryReflection {{ name: {:?}.into(), stage: Stages::{:?}, vertex_inputs: vec!{:?}, bindings: vec![",
                entry.name, entry.stage, entry.vertex_inputs).unwrap();
            for b in &entry.bindings {
                writeln!(generated, "ShaderBindingReflection {{ group: {}, binding: {}, visibility: Stages::{:?}, kind: BindingKind::{:?}, min_binding_size: {} }},",
                    b.group, b.binding, b.visibility, b.kind, b.min_binding_size).unwrap();
            }
            generated.push_str("] },\n");
        }
        generated.push_str("] } }),\n");
    }
    generated.push_str("] }");
    let output = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("baked.rs");
    std::fs::write(output, generated).unwrap();
}
