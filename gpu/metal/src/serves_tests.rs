//! One rule for which vertex entries a layout set serves (LLP 1187 D3), read the same by
//! the bake's translation, the record's verifier and frame preflight, over a generated set
//! of entries and layouts.
use super::*;
use exact_gpu_manifest::serves;

/// Entries reading locations 0 and 1 as floats, in every combination, and one reading none.
const FLOATS: &str = "
@vertex fn pair(@location(0) p: vec2f) -> @builtin(position) vec4f { return vec4f(p, 0., 1.); }
@vertex fn one(@location(1) x: f32) -> @builtin(position) vec4f { return vec4f(x); }
@vertex fn both(@location(0) p: vec2f, @location(1) x: f32) -> @builtin(position) vec4f {
    return vec4f(p, x, 1.);
}
@vertex fn none(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f { return vec4f(f32(i)); }
@fragment fn fs() -> @location(0) vec4f { return vec4f(1.); }";

/// An entry reading location 0 as an integer beside one reading it as a float.
const KINDS: &str = "
@vertex fn whole(@location(0) i: u32) -> @builtin(position) vec4f { return vec4f(f32(i)); }
@vertex fn real(@location(0) x: f32) -> @builtin(position) vec4f { return vec4f(x); }
@vertex fn none(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f { return vec4f(f32(i)); }
@fragment fn fs() -> @location(0) vec4f { return vec4f(1.); }";

fn layout(attributes: &[(VertexFormat, u32)]) -> VertexLayout {
    VertexLayout {
        stride: 16,
        step: VertexStep::Vertex,
        attributes: attributes
            .iter()
            .map(|&(format, location)| VertexAttribute {
                format,
                offset: 0,
                location,
            })
            .collect(),
    }
}

/// A library container listing one function, as `metallib` writes its function list.
fn listing(name: &str, stage: Stages) -> Vec<u8> {
    let mut group = b"NAME".to_vec();
    group.extend((name.len() as u16 + 1).to_le_bytes());
    group.extend(name.as_bytes());
    group.extend(b"\0TYPE\x01\x00");
    group.push(u8::from(stage == Stages::Fragment));
    group.extend(b"ENDT");
    let mut bytes = b"MTLB".to_vec();
    bytes.resize(24, 0);
    bytes.extend(40u64.to_le_bytes());
    bytes.extend((group.len() as u64 + 4).to_le_bytes());
    bytes.extend(1u32.to_le_bytes());
    bytes.extend((group.len() as u32 + 4).to_le_bytes());
    bytes.extend(group);
    bytes
}

fn preflight(
    variant: &BakedMetalVariant,
    vertex: &str,
    layouts: &[VertexLayout],
) -> Result<(), Refusal> {
    let mut desc = PipelineDesc {
        layout: Handle::new(0, 1),
        shader: Handle::new(0, 1),
        vertex_entry: ByteRange {
            offset: 0,
            length: vertex.len() as u32,
        },
        fragment_entry: Some(ByteRange {
            offset: vertex.len() as u32,
            length: 2,
        }),
        vertices: layouts.to_vec(),
        targets: vec![ColorTarget {
            format: Format::Rgba8Unorm,
            blend: None,
            write_mask: 15,
        }],
        depth: None,
        topology: Topology::TriangleList,
        strip_index: None,
        samples: SampleCount::One,
        cull: Cull::None,
        front: FrontFace::Ccw,
    };
    desc.shader = Handle::new(0, 1);
    let frame = Frame {
        commands: vec![
            Command::CreateBakedShaderModule(Handle::new(0, 1), variant.key, Default::default()),
            Command::CreatePipelineLayout(Handle::new(0, 1), vec![]),
            Command::CreateRenderPipeline(Handle::new(0, 1), desc),
        ],
        bytes: format!("{vertex}fs").into_bytes(),
    };
    let empty = Map::new();
    let mut checks = Checks::new(&frame, &empty, |key, layouts| {
        Some(variant)
            .filter(|v| v.key == key && layouts.is_none_or(|l| *l == v.vertex_layouts_hash))
    });
    let table = ResourceTable::new(1, Capabilities::default());
    validate_native(&frame, &table, |c, view| checks.command(c, view)).map(drop)
}

fn record(wgsl: &str, layouts: &[VertexLayout], stages: Vec<MetalStageSlots>) -> BakedMetalVariant {
    let reflection = exact_gpu_bake::translate_metal(wgsl, &[])
        .unwrap()
        .reflection;
    let libraries = stages
        .iter()
        .map(|s| listing(&s.entry_msl, s.stage))
        .collect();
    BakedMetalVariant::new(layouts.to_vec(), abi(), reflection, stages, libraries)
}

fn verify(v: &BakedMetalVariant) -> Result<(), String> {
    v.verify(
        MetalTarget::MacOs,
        BUFFER_LIMIT,
        TEXTURE_LIMIT,
        SAMPLER_LIMIT,
    )
}

#[test]
fn bake_verifier_and_preflight_agree_on_served_entries() {
    use VertexFormat::*;
    let sets = [
        vec![],
        vec![layout(&[(Float32x2, 0)])],
        vec![layout(&[(Unorm8x4, 0)])],
        vec![layout(&[(Uint32, 0)])],
        vec![layout(&[(Float32, 1)])],
        vec![layout(&[(Uint32, 1)])],
        vec![layout(&[(Float32x2, 0), (Float32, 1)])],
        vec![layout(&[(Float32x2, 0)]), layout(&[(Float32, 1)])],
        vec![layout(&[(Float32x4, 0), (Float32x3, 1)])],
        vec![layout(&[(Float32, 2)])],
    ];
    let (mut agreed, mut refused, mut overheld) = (0, 0, 0);
    // No layout serves both of KINDS' entries that read location 0.
    for (wgsl, full) in [(FLOATS, &sets[6]), (KINDS, &sets[0])] {
        let all = exact_gpu_bake::translate_metal(wgsl, full).unwrap().stages;
        for layouts in &sets {
            let reflection = exact_gpu_bake::translate_metal(wgsl, &[])
                .unwrap()
                .reflection;
            let vertex = reflection
                .entries
                .iter()
                .filter(|e| e.stage == Stages::Vertex);
            let t = match exact_gpu_bake::translate_metal(wgsl, layouts) {
                Ok(t) => t,
                Err(reason) => {
                    // Formats that disagree with an input's kind are refused, as by the Vulkan
                    // bake, and leave no record: preflight refuses every pipeline over them.
                    assert!(reason.contains("disagrees"), "{reason}");
                    let other = record(wgsl, &[], vec![]);
                    for e in vertex {
                        let refusal = preflight(&other, &e.name, layouts).unwrap_err();
                        assert!(
                            refusal.reason.starts_with("missing Metal variant"),
                            "{refusal:?}"
                        );
                        refused += 1;
                    }
                    continue;
                }
            };
            let v = record(wgsl, layouts, t.stages.clone());
            verify(&v).unwrap();
            for e in vertex {
                let rule = serves(e, layouts);
                let held = t.stages.iter().any(|s| s.entry_wgsl == e.name);
                let admitted = preflight(&v, &e.name, layouts);
                assert_eq!(held, rule, "{} over {layouts:?}", e.name);
                assert_eq!(
                    admitted.is_ok(),
                    rule,
                    "{} over {layouts:?}: {admitted:?}",
                    e.name
                );
                if let (false, Some(slots)) = (rule, all.iter().find(|s| s.entry_wgsl == e.name)) {
                    // A record that holds the entry anyway is refused by the verifier.
                    let mut stages = t.stages.clone();
                    stages.push(slots.clone());
                    let order =
                        |s: &MetalStageSlots| all.iter().position(|a| a.entry_wgsl == s.entry_wgsl);
                    stages.sort_by_key(order);
                    let refusal = verify(&record(wgsl, layouts, stages)).unwrap_err();
                    assert!(refusal.starts_with("Metal entry map holds"), "{refusal}");
                    overheld += 1;
                }
                agreed += 1;
            }
        }
    }
    println!(
        "{agreed} vertex entry and layout pairs agree ({overheld} unserved, each refused when \
         held); {refused} refused with their layouts"
    );
    assert!(
        agreed >= 44 && overheld >= 12 && refused >= 26,
        "{agreed} agreed, {overheld} unserved, {refused} refused"
    );
}

fn abi() -> MetalAbi {
    MetalAbi {
        manifest_version: MANIFEST_VERSION,
        target: MetalTarget::MacOs,
        min_os: "14.0".into(),
        msl_version: (2, 4),
        math_mode: MetalMathMode::DefaultFast,
        preserve_invariance: true,
        bounds_check_policy: "restrict".into(),
        translator_version: "naga-30.0.2".into(),
        compiler_version: "listing".into(),
    }
}
