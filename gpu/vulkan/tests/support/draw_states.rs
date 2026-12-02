//! One pass whose draws follow a change of pipeline, of each group, of each vertex slice and
//! of the index slice and format, and the passes that make a draw invalid after a valid one.
//! The command set has no dynamic offset to change. The build bakes the shader.
use exact_gpu_device::*;

pub const SHADER: &str = "
@group(0) @binding(0) var<uniform> a: vec4f;
@group(1) @binding(0) var<uniform> b: vec4f;
struct V { @builtin(position) p: vec4f, @location(0) @interpolate(flat) c: vec4f }
@vertex fn blend(@builtin(vertex_index) i: u32, @location(0) x: vec4f, @location(1) y: vec4f) -> V {
    let p = vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.5, 1.0);
    return V(p, x * 0.5 + y * 0.25 + a * 0.125 + b * 0.125);
}
@fragment fn paint(v: V) -> @location(0) vec4f { return v.c; }
";

pub const WIDTH: u32 = 16;
/// Buffers: eight vertices, two instances, four uniforms 256 bytes apart, four 16-bit indices,
/// three 32-bit indices, and one set of indirect arguments.
const VERTICES: u32 = 0;
const INSTANCES: u32 = 1;
const UNIFORMS: u32 = 2;
const NARROW: u32 = 3;
const WIDE: u32 = 4;
const ARGUMENTS: u32 = 5;
/// Pipelines: one element of slot 0 a vertex, and every other element.
pub const DENSE: u32 = 0;
pub const SPARSE: u32 = 1;
/// Groups: two for each slot that hold the shader's 16 bytes, and one for each that hold 8.
pub const GROUPS: [[u32; 2]; 2] = [[0, 1], [2, 3]];
pub const SMALL: [u32; 2] = [4, 5];

thread_local! {
    /// The generation the frames made on this thread name in their handles.
    static GENERATION: std::cell::Cell<u32> = const { std::cell::Cell::new(1) };
}

fn h<K>(index: u32) -> Handle<K> {
    Handle::new(index, GENERATION.get())
}

/// A launch frame whose handles name a later generation, for a device that has recovered.
#[allow(dead_code)]
pub fn launch_in(generation: u32, pipelines: u32) -> Frame {
    GENERATION.set(generation);
    let frame = launch(pipelines);
    GENERATION.set(1);
    frame
}

pub fn pipeline(index: u32) -> Command {
    Command::SetPipeline(h(index))
}

pub fn group(slot: u32, index: u32) -> Command {
    Command::SetBindGroup(slot, h(index))
}

pub fn vertices(offset: u64, size: u64) -> Command {
    Command::SetVertexBuffer(0, h(VERTICES), offset, size)
}

pub fn instances(offset: u64, size: u64) -> Command {
    Command::SetVertexBuffer(1, h(INSTANCES), offset, size)
}

pub fn narrow(size: u64) -> Command {
    Command::SetIndexBuffer(h(NARROW), IndexFormat::Uint16, 0, size)
}

pub fn wide(format: IndexFormat) -> Command {
    Command::SetIndexBuffer(h(WIDE), format, 0, 12)
}

pub fn draw(vertices: u32, instances: std::ops::Range<u32>) -> Command {
    let instances = Span {
        start: instances.start,
        end: instances.end,
    };
    Command::Draw(
        Span {
            start: 0,
            end: vertices,
        },
        instances,
    )
}

pub fn indexed(indices: u32) -> Command {
    Command::DrawIndexed(
        Span {
            start: 0,
            end: indices,
        },
        0,
        Span { start: 0, end: 1 },
    )
}

pub fn indirect() -> Command {
    Command::DrawIndirect(h(ARGUMENTS), 0)
}

/// A valid start: the dense pipeline, both groups, `size` bytes of vertices, both instances.
pub fn start(size: u64) -> Vec<Command> {
    vec![
        pipeline(DENSE),
        group(0, GROUPS[0][0]),
        group(1, GROUPS[1][0]),
        vertices(0, size),
        instances(0, 32),
        draw(3, 0..1),
    ]
}

/// Every object, then one pass of `pass`, then the target read back.
pub fn frame(pass: Vec<Command>) -> Frame {
    frame_of(2, pass)
}

/// As many dense pipelines as asked beyond the first two, each writing other channels, and a
/// draw with every pipeline into its own column.
pub fn launch(pipelines: u32) -> Frame {
    assert!(pipelines <= WIDTH);
    let mut pass = start(128);
    let one = pass.pop().unwrap();
    for index in 0..pipelines {
        pass.push(pipeline(index));
        pass.push(Command::SetScissor(Rect {
            x: index,
            y: 0,
            width: 1,
            height: 4,
        }));
        pass.push(one.clone());
    }
    frame_of(pipelines, pass)
}

fn frame_of(pipelines: u32, pass: Vec<Command>) -> Frame {
    use Command::*;
    let mut bytes = Vec::new();
    let mut commands = Vec::new();
    let mut put = |data: &[u8]| {
        let range = ByteRange {
            offset: bytes.len() as u32,
            length: data.len() as u32,
        };
        bytes.extend_from_slice(data);
        range
    };
    let floats =
        |values: &[f32]| -> Vec<u8> { values.iter().flat_map(|v| v.to_le_bytes()).collect() };
    let elements: Vec<f32> = (0..8)
        .flat_map(|k| [k as f32 / 8., (k + 1) as f32 / 8., 1. - k as f32 / 8., 1.])
        .collect();
    let mut uniforms = vec![0u8; 784];
    for (k, value) in [
        [1., 0., 0., 1.],
        [0., 1., 0., 1.],
        [0., 0., 1., 1.],
        [1., 1., 0., 0.],
    ]
    .iter()
    .enumerate()
    {
        uniforms[k * 256..k * 256 + 16].copy_from_slice(&floats(value));
    }
    let narrow: Vec<u8> = [0u16, 1, 2, 0]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    let wide: Vec<u8> = [0u32, 1, 2].iter().flat_map(|i| i.to_le_bytes()).collect();
    let arguments: Vec<u8> = [3u32, 1, 0, 0]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    for (index, usage, data) in [
        (VERTICES, BufferUsage::VERTEX, floats(&elements)),
        (
            INSTANCES,
            BufferUsage::VERTEX,
            floats(&[0.5, 0., 1., 1., 0., 1., 0.5, 1.]),
        ),
        (UNIFORMS, BufferUsage::UNIFORM, uniforms),
        (NARROW, BufferUsage::INDEX, narrow),
        (WIDE, BufferUsage::INDEX, wide),
        (ARGUMENTS, BufferUsage::INDIRECT, arguments),
    ] {
        let desc = BufferDesc {
            size: data.len() as u64,
            usage: BufferUsage(usage.0 | BufferUsage::COPY_DST.0),
        };
        commands.push(CreateBuffer(h(index), desc));
        commands.push(WriteBuffer {
            buffer: h(index),
            offset: 0,
            bytes: put(&data),
        });
    }
    let target = TextureDesc {
        size: Size {
            width: WIDTH,
            height: 4,
        },
        format: Format::Rgba8Unorm,
        usage: TextureUsage(TextureUsage::RENDER_ATTACHMENT.0 | TextureUsage::COPY_SRC.0),
        samples: SampleCount::One,
        layers: 0,
    };
    commands.push(CreateTexture(h(0), target));
    commands.push(CreateTextureView(h(0), h(0)));
    let source = put(SHADER.as_bytes());
    commands.push(CreateShaderModule(h(0), source, Capabilities::default()));
    let uniform = vec![BindingLayout {
        binding: 0,
        kind: BindingKind::Uniform,
        visibility: Stages::Vertex,
    }];
    for slot in 0..2 {
        commands.push(CreateBindGroupLayout(h(slot), uniform.clone()));
    }
    for (index, slot, at, size) in [
        (GROUPS[0][0], 0, 0, 16),
        (GROUPS[0][1], 0, 256, 16),
        (GROUPS[1][0], 1, 512, 16),
        (GROUPS[1][1], 1, 768, 16),
        (SMALL[0], 0, 0, 8),
        (SMALL[1], 1, 512, 8),
    ] {
        let binding = Binding {
            binding: 0,
            resource: BindingResource::Buffer(h(UNIFORMS), at, size),
        };
        commands.push(CreateBindGroup(h(index), h(slot), vec![binding]));
    }
    commands.push(CreatePipelineLayout(h(0), vec![h(0), h(1)]));
    let (vertex_entry, fragment_entry) = (put(b"blend"), Some(put(b"paint")));
    for index in 0..pipelines {
        let (stride, offset) = if index == SPARSE { (32, 16) } else { (16, 0) };
        let attribute = |location, offset| VertexAttribute {
            format: VertexFormat::Float32x4,
            offset,
            location,
        };
        let desc = PipelineDesc {
            layout: h(0),
            shader: h(0),
            vertex_entry,
            fragment_entry,
            vertices: vec![
                VertexLayout {
                    stride,
                    step: VertexStep::Vertex,
                    attributes: vec![attribute(0, offset)],
                },
                VertexLayout {
                    stride: 16,
                    step: VertexStep::Instance,
                    attributes: vec![attribute(1, 0)],
                },
            ],
            targets: vec![ColorTarget {
                format: Format::Rgba8Unorm,
                blend: None,
                write_mask: 15 - index.saturating_sub(1) % 15,
            }],
            depth: None,
            topology: Topology::TriangleList,
            strip_index: None,
            samples: SampleCount::One,
            cull: Cull::None,
            front: FrontFace::Ccw,
        };
        commands.push(CreateRenderPipeline(h(index), desc));
    }
    commands.push(BeginRenderPass(PassDesc {
        colors: vec![ColorAttachment {
            view: h(0),
            resolve: None,
            load: ColorLoad::Clear([0., 0., 0., 1.].map(Scalar::new)),
            store: Store::Store,
        }],
        depth: None,
        reads: vec![],
        pass: 0,
    }));
    commands.extend(pass);
    commands.push(EndRenderPass);
    commands.push(ReadTexture {
        texture: h(0),
        into: 0,
    });
    Frame { commands, bytes }
}

/// A draw into its own column after each change of what is bound. A 32-bit index draw is
/// left out where the device cannot take every 32-bit index value.
pub fn changes(wide_indices: bool) -> Frame {
    let mut pass = Vec::new();
    let mut column = 0;
    let mut step = |bind: Vec<Command>, draw: Command| {
        pass.extend(bind);
        pass.push(Command::SetScissor(Rect {
            x: column,
            y: 0,
            width: 1,
            height: 4,
        }));
        pass.push(draw);
        column += 1;
    };
    let mut first = start(128);
    let one = first.pop().unwrap();
    step(first, one.clone());
    step(vec![pipeline(SPARSE)], one.clone());
    step(vec![group(0, GROUPS[0][1])], one.clone());
    step(vec![group(1, GROUPS[1][1])], one.clone());
    step(vec![pipeline(DENSE), vertices(64, 64)], one.clone());
    step(vec![instances(16, 16)], one);
    step(vec![vertices(0, 128), narrow(8)], indexed(3));
    if wide_indices {
        step(vec![wide(IndexFormat::Uint32)], indexed(3));
    }
    assert!(column <= WIDTH);
    frame(pass)
}

/// What a case binds anew before its last draw.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Change {
    Pipeline,
    Group,
    Vertices,
    /// The index slice or format, or only the draw's own spans.
    Other,
}

// The build bakes the shader and reads no invalid pass.
#[allow(dead_code)]
pub struct Invalid {
    pub name: &'static str,
    pub change: Change,
    /// A pass that is valid up to its last command, which is the refused draw.
    pub pass: Vec<Command>,
    pub refusal: &'static str,
}

/// `strict` is whether a sized robust binding keeps a GPU-selected fetch in a partial slice,
/// `wide_indices` whether every 32-bit index value is in range, and `indirect` whether the
/// device grants indirect draws.
pub fn invalid(strict: bool, wide_indices: bool, indirect_draws: bool) -> Vec<Invalid> {
    const SLICE: &str = "draw exceeds a bound vertex slice";
    const SMALL_BINDING: &str = "shader buffer binding too small";
    const INDICES: &str = "index count exceeds the bound slice";
    let case = |name, change, start: Vec<Command>, then: Vec<Command>, refusal| Invalid {
        name,
        change,
        pass: start.into_iter().chain(then).collect(),
        refusal,
    };
    let mut out = vec![
        case(
            "another pipeline reads further",
            Change::Pipeline,
            start(64),
            vec![pipeline(SPARSE), draw(3, 0..1)],
            SLICE,
        ),
        case(
            "a smaller buffer in group 0",
            Change::Group,
            start(64),
            vec![group(0, SMALL[0]), draw(3, 0..1)],
            SMALL_BINDING,
        ),
        case(
            "a smaller buffer in group 1",
            Change::Group,
            start(64),
            vec![group(1, SMALL[1]), draw(3, 0..1)],
            SMALL_BINDING,
        ),
        case(
            "a shorter vertex slice",
            Change::Vertices,
            start(128),
            vec![vertices(0, 32), draw(3, 0..1)],
            SLICE,
        ),
        case(
            "a shorter instance slice",
            Change::Vertices,
            start(64),
            vec![draw(3, 0..2), instances(0, 16), draw(3, 0..2)],
            SLICE,
        ),
        case(
            "a shorter index slice",
            Change::Other,
            start(128),
            vec![narrow(8), indexed(3), narrow(4), indexed(3)],
            INDICES,
        ),
        case(
            "a wider index format",
            Change::Other,
            start(128),
            vec![
                wide(IndexFormat::Uint16),
                indexed(6),
                wide(IndexFormat::Uint32),
                indexed(6),
            ],
            if wide_indices {
                INDICES
            } else {
                "fullDrawIndexUint32"
            },
        ),
        case(
            "more vertices",
            Change::Other,
            start(64),
            vec![draw(5, 0..1)],
            SLICE,
        ),
        case(
            "more instances",
            Change::Other,
            start(64),
            vec![draw(3, 0..3)],
            SLICE,
        ),
        case(
            "a first instance",
            Change::Other,
            start(64),
            vec![draw(3, 1..2)],
            "ungranted BaseInstance",
        ),
    ];
    if indirect_draws && !strict {
        out.push(case(
            "a partial slice under GPU-selected vertices",
            Change::Vertices,
            start(128),
            vec![indirect(), vertices(0, 64), indirect()],
            "GPU-selected vertices need the whole buffer",
        ));
    }
    out
}
