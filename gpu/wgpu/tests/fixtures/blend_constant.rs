//! The blend constant, judged against arithmetic: one frame of two passes over
//! an 8 x 8 `Rgba8Unorm` target, and the bytes each draw must leave, computed
//! here in `f64` from the blend equation and stored as an 8-bit target stores.
//!
//! Every product of a channel and a factor is a whole number of 1/255 steps,
//! so a driver that rounds each product before the sum stores the byte one
//! that rounds the sum does: the source and the clear are in fifteenths, the
//! constants of a pixel's first draw in seventeenths (255 is 15 x 17), and
//! a draw over another draw's result reads constants of 0 or 1. The
//! derivation asserts it in both orders of rounding.
use exact_gpu_device::*;

/// The fragment colour every draw blends.
const SOURCE: [f64; 4] = [9. / 15., 3. / 15., 12. / 15., 6. / 15.];
const CLEAR: [f64; 4] = [3. / 15., 6. / 15., 9. / 15., 12. / 15.];
const FIRST: [f32; 4] = [5. / 17., 9. / 17., 12. / 17., 15. / 17.];
const SECOND: [f32; 4] = [1.0, 0.0, 8. / 17., 3. / 17.];
/// Read over the fourth draw's result.
const THIRD: [f32; 4] = [1.0, 0.0, 1.0, 1.0];
const FOURTH: [f32; 4] = [2. / 17., 14. / 17., 0.0, 5. / 17.];

fn component(src: BlendFactor, dst: BlendFactor, operation: BlendOp) -> BlendComponent {
    BlendComponent {
        src,
        dst,
        operation,
    }
}

/// Pipelines 0 and 1 read the constant; pipeline 2 replaces with the source.
fn blends() -> [BlendState; 3] {
    use BlendFactor::*;
    [
        BlendState {
            color: component(Constant, OneMinusConstant, BlendOp::Add),
            alpha: component(Constant, OneMinusConstant, BlendOp::Add),
        },
        BlendState {
            color: component(One, OneMinusConstant, BlendOp::ReverseSubtract),
            alpha: component(OneMinusConstant, Constant, BlendOp::Add),
        },
        BlendState {
            color: component(One, Zero, BlendOp::Add),
            alpha: component(One, Zero, BlendOp::Add),
        },
    ]
}

/// A draw: pipeline, the constant set before it (none keeps the pass's), and
/// the scissor's columns and rows.
struct Step {
    pipeline: u32,
    constant: Option<[f32; 4]>,
    columns: [u32; 2],
    rows: [u32; 2],
}

/// Two passes, each setting its own constant before its first draw that
/// reads one. The first binds a pipeline whose constant is static between two
/// draws that read the first constant, then sets another; the second sets
/// two more.
fn passes() -> [Vec<Step>; 2] {
    passes_with([FIRST, SECOND, THIRD, FOURTH])
}
fn passes_with([first, second, third, fourth]: [[f32; 4]; 4]) -> [Vec<Step>; 2] {
    let step = |pipeline, constant, columns, rows| Step {
        pipeline,
        constant,
        columns,
        rows,
    };
    [
        vec![
            step(0, Some(first), [0, 2], [0, 4]),
            step(2, None, [2, 4], [0, 4]),
            step(0, None, [4, 6], [0, 4]),
            step(1, Some(second), [6, 8], [0, 4]),
        ],
        vec![
            step(1, Some(fourth), [0, 8], [4, 8]),
            step(0, Some(third), [4, 8], [6, 8]),
        ],
    ]
}

fn factor(f: BlendFactor, s: f64, d: f64, sa: f64, da: f64, k: f64) -> f64 {
    use BlendFactor::*;
    match f {
        Zero => 0.,
        One => 1.,
        Src => s,
        OneMinusSrc => 1. - s,
        SrcAlpha => sa,
        OneMinusSrcAlpha => 1. - sa,
        Dst => d,
        OneMinusDst => 1. - d,
        DstAlpha => da,
        OneMinusDstAlpha => 1. - da,
        Constant => k,
        OneMinusConstant => 1. - k,
    }
}

/// One channel of the blend equation, then the 8-bit store: clamped and
/// rounded to the nearest step, the sum rounded once and each product
/// rounded first; the frame is built so both give one byte, which this
/// asserts, with each product within a thousandth of a whole step.
fn store(b: &BlendComponent, s: f64, d: f64, sa: f64, da: f64, k: f64) -> u8 {
    let (fs, fd) = (
        factor(b.src, s, d, sa, da, k),
        factor(b.dst, s, d, sa, da, k),
    );
    let (p, q) = (s * fs * 255., d * fd * 255.);
    for v in [p, q] {
        assert!(
            (v - v.round()).abs() < 1e-3,
            "the fixture's product {v} is not a whole step"
        );
    }
    let combine = |p: f64, q: f64| match b.operation {
        BlendOp::Add => p + q,
        BlendOp::Subtract => p - q,
        BlendOp::ReverseSubtract => q - p,
        BlendOp::Min => s.min(d) * 255.,
        BlendOp::Max => s.max(d) * 255.,
    };
    let byte = |v: f64| v.clamp(0., 255.).round() as u8;
    let (sum, each) = (byte(combine(p, q)), byte(combine(p.round(), q.round())));
    assert_eq!(sum, each, "the two orders of rounding differ");
    sum
}

/// The bytes the frame must read back.
pub fn expected() -> Vec<u8> {
    expected_with([FIRST, SECOND, THIRD, FOURTH])
}
/// The bytes for other constants, which the derivation refuses unless
/// every product is a whole step.
pub fn expected_with(constants: [[f32; 4]; 4]) -> Vec<u8> {
    let quantize = |c: [f64; 4]| c.map(|v| (v * 255.).round() as u8);
    let mut pixels = vec![quantize(CLEAR); 64];
    let blends = blends();
    for pass in passes_with(constants) {
        let mut constant = None;
        for step in pass {
            constant = step.constant.or(constant);
            let b = &blends[step.pipeline as usize];
            for y in step.rows[0]..step.rows[1] {
                for x in step.columns[0]..step.columns[1] {
                    let p = &mut pixels[(y * 8 + x) as usize];
                    let d = p.map(|v| f64::from(v) / 255.);
                    let k = constant.unwrap_or_default().map(f64::from);
                    let (sa, da) = (SOURCE[3], d[3]);
                    *p = std::array::from_fn(|i| {
                        let part = if i < 3 { &b.color } else { &b.alpha };
                        store(part, SOURCE[i], d[i], sa, da, k[i])
                    });
                }
            }
        }
    }
    pixels.concat()
}

pub fn frame() -> Frame {
    let mut bytes = vec![];
    let mut add = |text: &[u8]| {
        let r = ByteRange {
            offset: bytes.len() as u32,
            length: text.len() as u32,
        };
        bytes.extend(text);
        r
    };
    let source = add(br#"
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = array(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3));
    return vec4f(p[i], 0.5, 1);
}
@fragment fn fs() -> @location(0) vec4f { return vec4f(0.6, 0.2, 0.8, 0.4); }
"#);
    let (vs, fs) = (add(b"vs"), add(b"fs"));
    fn h<K>(i: u32) -> Handle<K> {
        Handle::new(i, 1)
    }
    let mut commands = vec![
        Command::CreateTexture(
            h(0),
            TextureDesc {
                size: Size {
                    width: 8,
                    height: 8,
                },
                format: Format::Rgba8Unorm,
                usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
                samples: SampleCount::One,
                layers: 0,
            },
        ),
        Command::CreateTextureView(h(0), h(0)),
        Command::CreateShaderModule(h(0), source, Capabilities::default()),
        Command::CreatePipelineLayout(h(0), vec![]),
    ];
    for (i, blend) in blends().into_iter().enumerate() {
        commands.push(Command::CreateRenderPipeline(
            h(i as u32),
            PipelineDesc {
                layout: h(0),
                shader: h(0),
                vertex_entry: vs,
                fragment_entry: Some(fs),
                vertices: vec![],
                targets: vec![ColorTarget {
                    format: Format::Rgba8Unorm,
                    blend: Some(blend),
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
    let scalar = |v: f64| Scalar::new(v as f32);
    for (n, pass) in passes().into_iter().enumerate() {
        commands.push(Command::BeginRenderPass(PassDesc {
            colors: vec![ColorAttachment {
                view: h(0),
                resolve: None,
                load: match n {
                    0 => ColorLoad::Clear(CLEAR.map(scalar)),
                    _ => ColorLoad::Load,
                },
                store: Store::Store,
            }],
            depth: None,
            reads: vec![],
            pass: n as u32,
        }));
        for step in pass {
            if let Some([red, green, blue, alpha]) = step.constant.map(|k| k.map(Scalar::new)) {
                commands.push(Command::SetBlendConstant(BlendConstant {
                    red,
                    green,
                    blue,
                    alpha,
                }));
            }
            commands.extend([
                Command::SetPipeline(h(step.pipeline)),
                Command::SetScissor(Rect {
                    x: step.columns[0],
                    y: step.rows[0],
                    width: step.columns[1] - step.columns[0],
                    height: step.rows[1] - step.rows[0],
                }),
                Command::Draw(Span { start: 0, end: 3 }, Span { start: 0, end: 1 }),
            ]);
        }
        commands.push(Command::EndRenderPass);
    }
    commands.push(Command::ReadTexture {
        texture: h(0),
        into: 0,
    });
    Frame { commands, bytes }
}

/// The frame with every blend constant zero: a seeded executor that ignores
/// what `SetBlendConstant` names.
pub fn ignoring_constants() -> Frame {
    let mut f = frame();
    for c in &mut f.commands {
        if let Command::SetBlendConstant(k) = c {
            *k = BlendConstant {
                red: Scalar::new(0.),
                green: Scalar::new(0.),
                blue: Scalar::new(0.),
                alpha: Scalar::new(0.),
            };
        }
    }
    f
}
