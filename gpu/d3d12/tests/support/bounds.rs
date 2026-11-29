//! Shader reads outside their bindings, on the GPU (LLP 1187 D2, the bake's row). The
//! translator clamps an index into a uniform array to the array; a read-only storage buffer
//! and a texture are read through views that end at the binding and the texture, outside
//! which Direct3D 12 reads zero.
use super::*;

const OUT_OF_RANGE: &str = "@group(0) @binding(0) var<storage, read> s: array<u32>;
@group(0) @binding(1) var<uniform> u: array<vec4f, 1>;
@group(0) @binding(2) var t: texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}
@fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f {
    let i = u32(p.x) + 1u;
    return vec4f(f32(s[i]) / 255.0, u[i].x, textureLoad(t, vec2i(i32(i), 0), 0).x, 1.0);
}";

/// One pixel reads index 1 of each binding. The buffer's first word is 64 and its second
/// 65,280 (only its second byte set), the uniform's one element is 0.25 and 1.0 follows it,
/// and the texture is one white texel. With a storage binding of 4 bytes, and of 5 (which ends
/// inside the second word), the pixel is (0, 64, 0, 255): the storage word not wholly inside
/// its binding and the texel past the texture read zero, and the uniform index is clamped to
/// element 0; 255 in any channel would mean a read outside the binding.
#[test]
fn reads_outside_a_binding_stay_inside_it() {
    let _serial = serial();
    for storage in [4, 5] {
        reads_outside(storage);
    }
}

fn reads_outside(storage: u64) {
    let record = bake(OUT_OF_RANGE, &[vec![]]);
    let mut bytes = Vec::new();
    let mut put = |data: &[u8]| {
        let at = bytes.len() as u32;
        bytes.extend_from_slice(data);
        ByteRange {
            offset: at,
            length: data.len() as u32,
        }
    };
    let words: Vec<u8> = [64u32, 65_280]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    let words = put(&words);
    let floats: Vec<u8> = [0.25f32, 0.25, 0.25, 0.25, 1., 1., 1., 1.]
        .iter()
        .flat_map(|f| f.to_le_bytes())
        .collect();
    let floats = put(&floats);
    let white = put(&[255; 4]);
    let (vs, fs) = (put(b"vs"), put(b"fs"));
    let one = Size {
        width: 1,
        height: 1,
    };
    let texture = |usage| TextureDesc {
        size: one,
        format: Format::Rgba8Unorm,
        usage,
        samples: SampleCount::One,
        layers: 0,
    };
    let entry = |binding, kind| BindingLayout {
        binding,
        visibility: Stages::Fragment,
        kind,
    };
    let frame = Frame {
        commands: vec![
            Command::CreateTexture(h(0), texture(ATTACHMENT)),
            Command::CreateTextureView(h(0), h(0)),
            Command::CreateTexture(
                h(1),
                texture(TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_DST),
            ),
            Command::CreateTextureView(h(1), h(1)),
            Command::WriteTexture(
                h(1),
                Rect {
                    x: 0,
                    y: 0,
                    width: 1,
                    height: 1,
                },
                white,
                4,
                0,
            ),
            Command::CreateBuffer(
                h(0),
                BufferDesc {
                    size: 512,
                    usage: BufferUsage::STORAGE | BufferUsage::UNIFORM | BufferUsage::COPY_DST,
                },
            ),
            Command::WriteBuffer {
                buffer: h(0),
                offset: 0,
                bytes: words,
            },
            Command::WriteBuffer {
                buffer: h(0),
                offset: 256,
                bytes: floats,
            },
            Command::CreateBakedShaderModule(h(0), record.reflection.key, Capabilities::default()),
            Command::CreateBindGroupLayout(
                h(0),
                vec![
                    entry(0, BindingKind::StorageRead),
                    entry(1, BindingKind::Uniform),
                    entry(2, BindingKind::Texture),
                ],
            ),
            Command::CreateBindGroup(
                h(0),
                h(0),
                vec![
                    Binding {
                        binding: 0,
                        resource: BindingResource::Buffer(h(0), 0, storage),
                    },
                    Binding {
                        binding: 1,
                        resource: BindingResource::Buffer(h(0), 256, 16),
                    },
                    Binding {
                        binding: 2,
                        resource: BindingResource::Texture(h(1)),
                    },
                ],
            ),
            Command::CreatePipelineLayout(h(0), vec![h(0)]),
            Command::CreateRenderPipeline(
                h(0),
                PipelineDesc {
                    layout: h(0),
                    shader: h(0),
                    vertex_entry: vs,
                    fragment_entry: Some(fs),
                    vertices: vec![],
                    targets: vec![ColorTarget {
                        format: Format::Rgba8Unorm,
                        blend: None,
                        write_mask: 0xf,
                    }],
                    depth: None,
                    topology: Topology::TriangleList,
                    strip_index: None,
                    samples: SampleCount::One,
                    cull: Cull::None,
                    front: FrontFace::Ccw,
                },
            ),
            Command::BeginRenderPass(PassDesc {
                colors: vec![ColorAttachment {
                    view: h(0),
                    resolve: None,
                    load: ColorLoad::Clear([Scalar::new(0.); 4]),
                    store: Store::Store,
                }],
                depth: None,
                reads: vec![h(1)],
                pass: 0,
            }),
            Command::SetPipeline(h(0)),
            Command::SetBindGroup(0, h(0)),
            Command::Draw(Span { start: 0, end: 3 }, Span { start: 0, end: 1 }),
            Command::EndRenderPass,
            Command::ReadTexture {
                texture: h(0),
                into: 1,
            },
        ],
        bytes,
    };
    let mut device = native(Capabilities::default());
    device.register_shaders(vec![record]).unwrap();
    let pixel = readback(&replay(&mut device, SubmissionId(1), &frame));
    assert_eq!(pixel, [0, 64, 0, 255], "storage binding of {storage} bytes");
    assert_clean(device, "bounds");
}
