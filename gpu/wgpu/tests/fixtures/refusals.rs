//! Malformed uses of `SetBlendConstant` and `CopyTexture`, each a whole
//! frame that first writes a buffer, then makes what it needs and then
//! misuses one command, with the refusal every reader must give it by name;
//! and frames every reader must accept. The shared validator, the
//! reference, Metal and the browser ring's reader with no validator are
//! held to the same names (`refusal-cases.hex` carries the frames to the
//! ring).
use exact_gpu_device::*;

/// A refused frame's expected name, or `None` for a frame every reader accepts.
pub struct Case {
    pub name: String,
    pub refusal: Option<&'static str>,
    pub frame: Frame,
}

fn h<K>(i: u32) -> Handle<K> {
    Handle::new(i, 1)
}

const SHADER: &[u8] = br#"
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = array(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3));
    return vec4f(p[i], 0.5, 1);
}
@fragment fn fs() -> @location(0) vec4f { return vec4f(0.6, 0.2, 0.8, 0.4); }
"#;

/// The buffer write every frame begins with, which a refused frame must
/// not run.
fn write() -> Vec<Command> {
    vec![
        Command::CreateBuffer(
            h(0),
            BufferDesc {
                size: 4,
                usage: BufferUsage::COPY_DST,
            },
        ),
        Command::WriteBuffer {
            buffer: h(0),
            offset: 0,
            bytes: ByteRange {
                offset: 0,
                length: 4,
            },
        },
    ]
}

fn texture(format: Format, usage: TextureUsage, samples: SampleCount, layers: u32) -> TextureDesc {
    TextureDesc {
        size: Size {
            width: 4,
            height: 4,
        },
        format,
        usage,
        samples,
        layers,
    }
}

/// A frame with the write, a 4 x 4 target, a pipeline that reads the blend
/// constant (1) and one that does not (2), then `passes`.
fn constant_frame(passes: Vec<Vec<Command>>, outside: Vec<Command>) -> Frame {
    let mut bytes = vec![7; 4];
    let mut add = |text: &[u8]| {
        let r = ByteRange {
            offset: bytes.len() as u32,
            length: text.len() as u32,
        };
        bytes.extend(text);
        r
    };
    let (source, vs, fs) = (add(SHADER), add(b"vs"), add(b"fs"));
    let mut commands = write();
    commands.extend([
        Command::CreateTexture(
            h(0),
            texture(
                Format::Rgba8Unorm,
                TextureUsage::RENDER_ATTACHMENT,
                SampleCount::One,
                0,
            ),
        ),
        Command::CreateTextureView(h(0), h(0)),
        Command::CreateShaderModule(h(0), source, Capabilities::default()),
        Command::CreatePipelineLayout(h(0), vec![]),
    ]);
    let component = |src, dst| BlendComponent {
        src,
        dst,
        operation: BlendOp::Add,
    };
    use BlendFactor::*;
    for (i, (src, dst)) in [(Constant, OneMinusConstant), (One, Zero)]
        .into_iter()
        .enumerate()
    {
        commands.push(Command::CreateRenderPipeline(
            h(i as u32 + 1),
            PipelineDesc {
                layout: h(0),
                shader: h(0),
                vertex_entry: vs,
                fragment_entry: Some(fs),
                vertices: vec![],
                targets: vec![ColorTarget {
                    format: Format::Rgba8Unorm,
                    blend: Some(BlendState {
                        color: component(src, dst),
                        alpha: component(src, dst),
                    }),
                    write_mask: 15,
                }],
                depth: None,
                topology: Topology::TriangleList,
                strip_index: None,
                samples: SampleCount::One,
                cull: Cull::None,
                front: FrontFace::Ccw,
            },
        ));
    }
    commands.extend(outside);
    for body in passes {
        commands.push(Command::BeginRenderPass(PassDesc {
            colors: vec![ColorAttachment {
                view: h(0),
                resolve: None,
                load: ColorLoad::Clear([Scalar::new(0.); 4]),
                store: Store::Store,
            }],
            depth: None,
            reads: vec![],
            pass: 0,
        }));
        commands.extend(body);
        commands.push(Command::EndRenderPass);
    }
    Frame { commands, bytes }
}

fn constant(channels: [f32; 4]) -> Command {
    let [red, green, blue, alpha] = channels.map(Scalar::new);
    Command::SetBlendConstant(BlendConstant {
        red,
        green,
        blue,
        alpha,
    })
}

fn draw(pipeline: u32) -> Vec<Command> {
    vec![
        Command::SetPipeline(h(pipeline)),
        Command::Draw(Span { start: 0, end: 3 }, Span { start: 0, end: 1 }),
    ]
}

/// A frame with the write, textures 1 and 2 as `a` and `b`, and `copy`.
fn copy_frame(a: TextureDesc, b: TextureDesc, copy: Command) -> Frame {
    let mut commands = write();
    commands.extend([
        Command::CreateTexture(h(1), a),
        Command::CreateTexture(h(2), b),
        copy,
    ]);
    Frame {
        commands,
        bytes: vec![7; 4],
    }
}

fn copy(source: u32, region: [u32; 4], target: u32, at: [u32; 2]) -> Command {
    let [x, y, width, height] = region;
    Command::CopyTexture {
        source: h(source),
        region: Rect {
            x,
            y,
            width,
            height,
        },
        target: h(target),
        x: at[0],
        y: at[1],
    }
}

pub fn cases() -> Vec<Case> {
    let mut out = vec![];
    let mut case = |name: String, refusal, frame| {
        out.push(Case {
            name,
            refusal,
            frame,
        })
    };
    // The blend constant.
    let bad = [f32::NAN, f32::INFINITY, -0.25, 1.5];
    for channel in 0..4 {
        for value in bad {
            let mut k = [0.5; 4];
            k[channel] = value;
            case(
                format!("constant channel {channel} {value}"),
                Some("invalid blend constant"),
                constant_frame(vec![vec![constant(k)]], vec![]),
            );
        }
    }
    case(
        "constant outside a pass".into(),
        Some("pass ordering"),
        constant_frame(vec![], vec![constant([0.5; 4])]),
    );
    case(
        "constant never set".into(),
        Some("blend constant unset"),
        constant_frame(vec![draw(1)], vec![]),
    );
    case(
        "constant set in the pass before".into(),
        Some("blend constant unset"),
        constant_frame(
            vec![[vec![constant([0.5; 4])], draw(1)].concat(), draw(1)],
            vec![],
        ),
    );
    case(
        "constant set after a static pipeline's draw".into(),
        None,
        constant_frame(
            vec![[draw(2), vec![constant([0.; 4])], draw(1), draw(2)].concat()],
            vec![],
        ),
    );
    case(
        "constant at its bounds".into(),
        None,
        constant_frame(
            vec![[vec![constant([0., 1., 0., 1.])], draw(1)].concat()],
            vec![],
        ),
    );
    // Copies.
    use TextureUsage as U;
    let both = U::COPY_SRC | U::COPY_DST;
    let plain = texture(Format::Rgba8Unorm, both, SampleCount::One, 0);
    let regions: [(&str, [u32; 4], [u32; 2]); 5] = [
        ("empty", [0, 0, 0, 2], [0, 0]),
        ("past the source", [3, 0, 2, 2], [0, 0]),
        ("past the target", [0, 0, 2, 2], [3, 3]),
        ("overflowing", [1, 0, u32::MAX, 1], [0, 0]),
        ("flat", [0, 0, 2, 0], [0, 0]),
    ];
    for (name, region, at) in regions {
        case(
            format!("copy region {name}"),
            Some("copy region"),
            copy_frame(plain.clone(), plain.clone(), copy(1, region, 2, at)),
        );
    }
    let ordinary = copy(1, [0, 0, 2, 2], 2, [1, 1]);
    let usages = [
        (
            "source without COPY_SRC",
            texture(Format::Rgba8Unorm, U::COPY_DST, SampleCount::One, 0),
            plain.clone(),
        ),
        (
            "target without COPY_DST",
            plain.clone(),
            texture(Format::Rgba8Unorm, U::COPY_SRC, SampleCount::One, 0),
        ),
        (
            "multisampled source",
            texture(
                Format::Rgba8Unorm,
                both | U::RENDER_ATTACHMENT,
                SampleCount::Four,
                0,
            ),
            plain.clone(),
        ),
        (
            "multisampled target",
            plain.clone(),
            texture(
                Format::Rgba8Unorm,
                both | U::RENDER_ATTACHMENT,
                SampleCount::Four,
                0,
            ),
        ),
        (
            "array source",
            texture(Format::Rgba8Unorm, both, SampleCount::One, 2),
            plain.clone(),
        ),
    ];
    for (name, a, b) in usages {
        case(
            format!("copy usage {name}"),
            Some("copy usage"),
            copy_frame(a, b, ordinary.clone()),
        );
    }
    case(
        "copy between formats".into(),
        Some("copy textures"),
        copy_frame(
            plain.clone(),
            texture(Format::Bgra8Unorm, both, SampleCount::One, 0),
            ordinary.clone(),
        ),
    );
    case(
        "copy into its own texture".into(),
        Some("copy textures"),
        copy_frame(
            plain.clone(),
            plain.clone(),
            copy(1, [0, 0, 2, 2], 1, [2, 2]),
        ),
    );
    let depth = texture(Format::Depth32Float, both, SampleCount::One, 0);
    for (name, region, at) in [
        ("a corner", [0, 0, 2, 2], [0, 0]),
        ("offset into the target", [0, 0, 3, 3], [1, 1]),
        ("a row", [0, 1, 4, 1], [0, 1]),
    ] {
        case(
            format!("depth copy of {name}"),
            Some("depth copy region"),
            copy_frame(depth.clone(), depth.clone(), copy(1, region, 2, at)),
        );
    }
    case(
        "depth copy of the whole".into(),
        None,
        copy_frame(depth.clone(), depth, copy(1, [0, 0, 4, 4], 2, [0, 0])),
    );
    case(
        "copy of a region".into(),
        None,
        copy_frame(plain.clone(), plain.clone(), ordinary.clone()),
    );
    // A copy out of a texture its pass discarded, which reads as zero.
    let drawn = texture(
        Format::Rgba8Unorm,
        both | U::RENDER_ATTACHMENT,
        SampleCount::One,
        0,
    );
    let mut after = copy_frame(drawn, plain, ordinary);
    let at = after.commands.len() - 1;
    after.commands.splice(
        at..at,
        [
            Command::CreateTextureView(h(1), h(1)),
            Command::BeginRenderPass(PassDesc {
                colors: vec![ColorAttachment {
                    view: h(1),
                    resolve: None,
                    load: ColorLoad::Clear([Scalar::new(1.); 4]),
                    store: Store::Discard,
                }],
                depth: None,
                reads: vec![],
                pass: 0,
            }),
            Command::EndRenderPass,
        ],
    );
    case("copy after a discard".into(), None, after);
    out
}
