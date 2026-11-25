//! Shared acceptance commands; no backend or host state.
use exact_gpu_device::*;

fn arena(bytes: &mut Vec<u8>, data: &[u8]) -> ByteRange {
    let r = ByteRange {
        offset: bytes.len() as u32,
        length: data.len() as u32,
    };
    bytes.extend_from_slice(data);
    r
}
fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}
pub fn scene(g: u32) -> Frame {
    scene_at(
        g,
        SurfaceId(0),
        Size {
            width: 256,
            height: 256,
        },
        0,
    )
}
/// Independent resources for each acceptance surface; slot is fresh after a resize.
pub fn scene_at(g: u32, surface: SurfaceId, size: Size, slot: u32) -> Frame {
    let mut bytes = vec![];
    let shader = arena(&mut bytes, br#"
struct Uniforms { scale: vec4f }
@group(0) @binding(0) var<uniform> uniforms: Uniforms;
struct Out { @builtin(position) position: vec4f, @location(0) color: vec4f }
@vertex fn vs(@location(0) p: vec2f, @location(1) instance: vec4f, @location(2) color: vec4f) -> Out {
    var out: Out;
    out.position = vec4f((p * instance.z + instance.xy) * uniforms.scale.xy, instance.w, 1.0);
    out.color = color; return out;
}
@fragment fn fs(input: Out) -> @location(0) vec4f { return input.color; }
"#);
    let vs = arena(&mut bytes, b"vs");
    let fs = arena(&mut bytes, b"fs");
    let vertices = arena(
        &mut bytes,
        &floats(&[-1., -1., 1., -1., 1., 1., -1., -1., 1., 1., -1., 1.]),
    );
    let mut instances = vec![];
    for near in [true, false] {
        for row in 0..5 {
            for col in 0..10 {
                let x = (16 + col * 24) as f32 / 128. - 1.;
                let y = 1. - (24 + row * 48) as f32 / 128.;
                instances.extend_from_slice(&[
                    x,
                    y,
                    if near { 8. / 256. } else { 16. / 256. },
                    if near { 0.75 } else { 0.25 },
                    if near { 0. } else { 1. },
                    if near { 1. } else { 0. },
                    0.,
                    1.,
                ]);
            }
        }
    }
    let instances = arena(&mut bytes, &floats(&instances));
    let uniform = arena(&mut bytes, &floats(&[1., 1., 0., 0.]));
    let texture = Handle::new(slot * 100, g);
    let depth = Handle::new(slot * 100 + 1, g);
    let view = Handle::new(slot * 100, g);
    let depth_view = Handle::new(slot * 100 + 1, g);
    let vertex = Handle::new(slot * 100, g);
    let instance = Handle::new(slot * 100 + 1, g);
    let ub = Handle::new(slot * 100 + 2, g);
    let shader_h = Handle::new(slot * 100, g);
    let bgl = Handle::new(slot * 100, g);
    let bg = Handle::new(slot * 100, g);
    let layout = Handle::new(slot * 100, g);
    let pipeline = Handle::new(slot * 100, g);
    let mut commands = vec![
        Command::CreateTexture(
            texture,
            TextureDesc {
                size,
                format: Format::Rgba8Unorm,
                usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
                samples: SampleCount::One,
                layers: 0,
            },
        ),
        Command::CreateTexture(
            depth,
            TextureDesc {
                size,
                format: Format::Depth32Float,
                usage: TextureUsage::RENDER_ATTACHMENT,
                samples: SampleCount::One,
                layers: 0,
            },
        ),
        Command::CreateTextureView(view, texture),
        Command::CreateTextureView(depth_view, depth),
        Command::CreateShaderModule(shader_h, shader, Capabilities::default()),
        Command::CreateBindGroupLayout(
            bgl,
            vec![BindingLayout {
                binding: 0,
                visibility: Stages::Vertex,
                kind: BindingKind::Uniform,
            }],
        ),
        Command::CreatePipelineLayout(layout, vec![bgl]),
    ];
    for (h, r, usage) in [
        (vertex, vertices, BufferUsage::VERTEX),
        (instance, instances, BufferUsage::VERTEX),
        (ub, uniform, BufferUsage::UNIFORM),
    ] {
        commands.push(Command::CreateBuffer(
            h,
            BufferDesc {
                size: r.length as u64,
                usage: usage | BufferUsage::COPY_DST,
            },
        ));
        commands.push(Command::WriteBuffer {
            buffer: h,
            offset: 0,
            bytes: r,
        });
    }
    commands.extend([
        Command::CreateBindGroup(
            bg,
            bgl,
            vec![Binding {
                binding: 0,
                resource: BindingResource::Buffer(ub, 0, 16),
            }],
        ),
        Command::CreateRenderPipeline(
            pipeline,
            PipelineDesc {
                layout,
                shader: shader_h,
                vertex_entry: vs,
                fragment_entry: Some(fs),
                vertices: vec![
                    VertexLayout {
                        stride: 8,
                        step: VertexStep::Vertex,
                        attributes: vec![VertexAttribute {
                            format: VertexFormat::Float32x2,
                            offset: 0,
                            location: 0,
                        }],
                    },
                    VertexLayout {
                        stride: 32,
                        step: VertexStep::Instance,
                        attributes: vec![
                            VertexAttribute {
                                format: VertexFormat::Float32x4,
                                offset: 0,
                                location: 1,
                            },
                            VertexAttribute {
                                format: VertexFormat::Float32x4,
                                offset: 16,
                                location: 2,
                            },
                        ],
                    },
                ],
                targets: vec![ColorTarget {
                    format: Format::Rgba8Unorm,
                    blend: None,
                    write_mask: 15,
                }],
                depth: Some(DepthState {
                    format: Format::Depth32Float,
                    write: true,
                    compare: Compare::GreaterEqual,
                    stencil: StencilState::default(),
                    bias_constant: 0,
                    bias_slope: Scalar::new(0.0),
                }),
                topology: Topology::TriangleList,
                strip_index: None,
                samples: SampleCount::One,
                cull: Cull::None,
                front: FrontFace::Ccw,
            },
        ),
        Command::BeginRenderPass(PassDesc {
            colors: vec![ColorAttachment {
                resolve: None,
                view,
                load: ColorLoad::Clear([
                    Scalar::new(0.),
                    Scalar::new(0.),
                    Scalar::new(0.),
                    Scalar::new(1.),
                ]),
                store: Store::Store,
            }],
            depth: Some(DepthAttachment {
                view: depth_view,
                load: DepthLoad::Clear(Scalar::new(0.)),
                store: Store::Store,
            }),
            reads: vec![],
            pass: 0,
        }),
        Command::SetPipeline(pipeline),
        Command::SetBindGroup(0, bg),
        Command::SetVertexBuffer(0, vertex, 0, vertices.length as u64),
        Command::SetVertexBuffer(1, instance, 0, instances.length as u64),
        Command::Draw(Span { start: 0, end: 6 }, Span { start: 0, end: 100 }),
        Command::EndRenderPass,
        Command::ReadTexture { texture, into: 0 },
        Command::Present {
            target: PresentTarget::Surface { surface, texture },
        },
    ]);
    Frame { commands, bytes }
}

/// Acceptance variants share the native frame builder; unknown cases are refused.
pub fn case(g: u32, kind: u32, k: u32) -> Frame {
    let mut frame = scene(g);
    match kind {
        0 => {}
        1 | 6 | 7 => {
            let begin = frame
                .commands
                .iter()
                .position(|c| matches!(c, Command::BeginRenderPass(_)))
                .unwrap();
            frame.commands.drain(..begin);
            if kind != 1 {
                frame.bytes = floats(&[if kind == 6 { 0. } else { 1. }, 1., 0., 0.]);
                frame.commands.insert(
                    0,
                    Command::WriteBuffer {
                        buffer: Handle::new(2, g),
                        offset: 0,
                        bytes: ByteRange {
                            offset: 0,
                            length: 16,
                        },
                    },
                );
            }
        }
        2 => {
            frame = Frame {
                bytes: vec![],
                commands: vec![Command::CreateBuffer(
                    Handle::new(99, g),
                    BufferDesc {
                        size: 1 << 20,
                        usage: BufferUsage::COPY_DST,
                    },
                )],
            }
        }
        3 => {
            frame = Frame {
                bytes: vec![0; k as usize],
                commands: vec![Command::WriteBuffer {
                    buffer: Handle::new(99, g),
                    offset: 0,
                    bytes: ByteRange {
                        offset: 0,
                        length: k,
                    },
                }],
            }
        }
        5 => {
            for c in &mut frame.commands {
                if let Command::BeginRenderPass(p) = c {
                    p.colors[0].load = ColorLoad::Clear([
                        Scalar::new(0.),
                        Scalar::new(0.),
                        Scalar::new(1.),
                        Scalar::new(1.),
                    ]);
                }
            }
        }
        _ => panic!("unknown acceptance case"),
    }
    frame
}
