//! One vertex upload per stereo pair. Only the view uniform changes between eyes.
use super::layout;
use exact_game_render_core::ViewMath;
use exact_gpu_device::*;
use Command::*;

#[derive(Clone, Copy)]
pub enum Output {
    Shared,
    #[cfg(windows)]
    Readback(SampleCount),
    Direct(Format, SampleCount),
}
const MAX_BYTES: u64 = 128 * 36 * 24;
fn h<T>(index: u32) -> Handle<T> {
    Handle::new(index, 1)
}

fn setup(
    commands: &mut Vec<Command>,
    key: ShaderKey,
    uniform_size: u64,
    format: Format,
    samples: SampleCount,
) {
    commands.extend([
        CreateBuffer(
            h(0),
            BufferDesc {
                size: MAX_BYTES,
                usage: BufferUsage::COPY_DST | BufferUsage::VERTEX,
            },
        ),
        CreateBuffer(
            h(1),
            BufferDesc {
                size: uniform_size,
                usage: BufferUsage::COPY_DST | BufferUsage::UNIFORM,
            },
        ),
        CreateBindGroupLayout(
            h(0),
            vec![BindingLayout {
                binding: 0,
                visibility: Stages::Vertex,
                kind: BindingKind::Uniform,
            }],
        ),
        CreateBindGroup(
            h(0),
            h(0),
            vec![Binding {
                binding: 0,
                resource: BindingResource::Buffer(h(1), 0, uniform_size),
            }],
        ),
        CreatePipelineLayout(h(0), vec![h(0)]),
        CreateBakedShaderModule(h(0), key, Capabilities::default()),
        CreateRenderPipeline(
            h(0),
            PipelineDesc {
                layout: h(0),
                shader: h(0),
                vertex_entry: ByteRange {
                    offset: 0,
                    length: 2,
                },
                fragment_entry: Some(ByteRange {
                    offset: 2,
                    length: 2,
                }),
                vertices: layout::vertices(),
                targets: vec![ColorTarget {
                    format,
                    blend: None,
                    write_mask: 15,
                }],
                depth: Some(DepthState {
                    format: Format::Depth32Float,
                    write: true,
                    compare: Compare::Greater,
                    stencil: Default::default(),
                    bias_constant: 0,
                    bias_slope: Scalar::new(0.),
                }),
                topology: Topology::TriangleList,
                strip_index: None,
                samples,
                cull: Cull::None,
                front: FrontFace::Ccw,
            },
        ),
    ]);
}

pub fn frames(
    key: ShaderKey,
    views: [ViewMath; 2],
    vertices: &[u8],
    first: bool,
    output: Output,
) -> [Frame; 2] {
    std::array::from_fn(|i| frame(key, &views[i..=i], vertices, first, output, i as u32))
}

pub fn multiview(
    key: ShaderKey,
    views: [ViewMath; 2],
    vertices: &[u8],
    first: bool,
    output: Output,
) -> Frame {
    frame(key, &views, vertices, first, output, 0)
}

fn frame(
    key: ShaderKey,
    cameras: &[ViewMath],
    vertices: &[u8],
    first: bool,
    output: Output,
    eye: u32,
) -> Frame {
    let length = 64 * cameras.len() as u32;
    let color = eye * 3;
    let depth = color + 1;
    let multisample = color + 2;
    let [width, height] = cameras[0].size();
    let mut commands = Vec::new();
    let mut bytes = Vec::new();
    let attachment = TextureUsage::RENDER_ATTACHMENT;
    let sampled = attachment | TextureUsage::TEXTURE_BINDING;
    let (format, usage, samples) = match output {
        Output::Direct(format, samples) => (format, attachment, samples),
        Output::Shared => (Format::Rgba8UnormSrgb, sampled, SampleCount::One),
        #[cfg(windows)]
        Output::Readback(samples) => (
            Format::Rgba8UnormSrgb,
            sampled | TextureUsage::COPY_SRC,
            samples,
        ),
    };
    let resolve = samples != SampleCount::One;
    if first && eye == 0 {
        bytes.extend(b"vsfs");
        setup(&mut commands, key, u64::from(length), format, samples);
    }
    let mut declare = |id, format, usage, samples| {
        commands.push(CreateTexture(
            h(id),
            TextureDesc {
                size: Size { width, height },
                format,
                usage,
                samples,
                layers: 0,
            },
        ));
        commands.push(CreateTextureView(h(id), h(id)));
    };
    if first || matches!(output, Output::Direct(..)) {
        declare(color, format, usage, SampleCount::One);
    }
    if first {
        let private = if cfg!(target_os = "android") && resolve {
            attachment | TextureUsage::TRANSIENT
        } else {
            attachment
        };
        declare(depth, Format::Depth32Float, private, samples);
        if resolve {
            declare(multisample, format, private, samples);
        }
    }
    let offset = bytes.len() as u32;
    for camera in cameras {
        bytes.extend(camera.matrix().iter().flat_map(|n| n.to_le_bytes()));
    }
    commands.push(WriteBuffer {
        buffer: h(1),
        offset: 0,
        bytes: ByteRange { offset, length },
    });
    if eye == 0 && !vertices.is_empty() {
        commands.push(WriteBuffer {
            buffer: h(0),
            offset: 0,
            bytes: ByteRange {
                offset: bytes.len() as u32,
                length: vertices.len() as u32,
            },
        });
        bytes.extend_from_slice(vertices);
    }
    commands.push(BeginRenderPass(PassDesc {
        pass: eye,
        reads: vec![],
        colors: vec![ColorAttachment {
            view: h(if resolve { multisample } else { color }),
            resolve: resolve.then(|| h(color)),
            load: ColorLoad::Clear([0.012, 0.024, 0.054, 1.].map(Scalar::new)),
            store: if resolve {
                Store::Discard
            } else {
                Store::Store
            },
        }],
        depth: Some(DepthAttachment {
            view: h(depth),
            load: DepthLoad::Clear(Scalar::new(0.)),
            store: Store::Discard,
        }),
    }));
    if !vertices.is_empty() {
        commands.extend([
            SetPipeline(h(0)),
            SetBindGroup(0, h(0)),
            SetVertexBuffer(0, h(0), 0, vertices.len() as u64),
            Draw(
                Span {
                    start: 0,
                    end: vertices.len() as u32 / 24,
                },
                Span { start: 0, end: 1 },
            ),
        ]);
    }
    commands.push(EndRenderPass);
    #[cfg(windows)]
    if matches!(output, Output::Readback(_)) {
        commands.push(ReadTexture {
            texture: h(color),
            into: u64::from(eye),
        });
    }
    if !matches!(output, Output::Direct(..)) {
        commands.push(Present {
            target: PresentTarget::SharedTexture(h(color)),
        });
    }
    Frame { commands, bytes }
}

#[cfg(test)]
#[path = "draw_tests.rs"]
mod tests;
