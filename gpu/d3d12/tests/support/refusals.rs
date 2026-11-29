//! Frames shared validation accepts and this executor must refuse before any native call:
//! each one would reach the runtime outside its limits, read outside a binding or a bound
//! slice, or panic in recording (LLP 1187 D2).
use super::*;

/// Submits a frame and returns its refusal, checking that nothing was made or recorded.
fn refused(device: &mut D3d12Device, frame: &Frame) -> Refusal {
    let (objects, serial) = (device.objects.len(), device.serial);
    device.submit(SubmissionId(9), frame);
    let replies = device.poll();
    let [
        Reply {
            body: ReplyBody::Refused(refusal),
            ..
        },
    ] = &replies[..]
    else {
        panic!("not refused: {replies:?}");
    };
    assert_eq!((device.objects.len(), device.serial), (objects, serial));
    refusal.clone()
}

fn reason(frame: &Frame, record: Option<BakedDxilShader>, caps: Capabilities) -> (u32, String) {
    let mut device = native(caps);
    if let Some(record) = record {
        device.register_shaders(vec![record]).unwrap();
    }
    let refusal = refused(&mut device, frame);
    assert_clean(device, "refusal");
    (refusal.command_index, refusal.reason)
}

fn index(frame: &Frame, pick: impl Fn(&Command) -> bool) -> u32 {
    frame.commands.iter().position(pick).unwrap() as u32
}

fn texture(size: u32, format: Format, usage: TextureUsage, samples: SampleCount) -> TextureDesc {
    TextureDesc {
        size: Size {
            width: size,
            height: size,
        },
        format,
        usage,
        samples,
        layers: 0,
    }
}

#[test]
fn an_empty_pass_is_refused() {
    let _serial = serial();
    let pass = PassDesc {
        colors: vec![],
        depth: None,
        reads: vec![],
        pass: 0,
    };
    let frame = Frame {
        commands: vec![Command::BeginRenderPass(pass), Command::EndRenderPass],
        bytes: vec![],
    };
    let (at, why) = reason(&frame, None, Capabilities::default());
    assert!(at == 0 && why.contains("empty render pass"), "{why}");
}

#[test]
fn nine_colour_attachments_are_refused() {
    let _serial = serial();
    let mut commands = Vec::new();
    for i in 0..9 {
        let desc = texture(4, Format::Rgba8Unorm, ATTACHMENT, SampleCount::One);
        commands.push(Command::CreateTexture(h(i), desc));
        commands.push(Command::CreateTextureView(h(i), h(i)));
    }
    let colors = (0..9)
        .map(|i| ColorAttachment {
            view: h(i),
            resolve: None,
            load: ColorLoad::Clear([Scalar::new(0.); 4]),
            store: Store::Store,
        })
        .collect();
    commands.push(Command::BeginRenderPass(PassDesc {
        colors,
        depth: None,
        reads: vec![],
        pass: 0,
    }));
    commands.push(Command::EndRenderPass);
    let frame = Frame {
        commands,
        bytes: vec![],
    };
    let (at, why) = reason(&frame, None, Capabilities::default());
    assert!(at == 18 && why.contains("render target limit"), "{why}");
}

#[test]
fn a_scissor_outside_the_attachments_is_refused() {
    let _serial = serial();
    let record = triangle_record();
    let mut frame = triangle_frame(record.reflection.key);
    let at = index(&frame, |c| matches!(c, Command::SetPipeline(_))) as usize + 1;
    let rect = Rect {
        x: 4,
        y: 0,
        width: 8,
        height: 8,
    };
    frame.commands.insert(at, Command::SetScissor(rect));
    let (index, why) = reason(&frame, Some(record), Capabilities::default());
    assert!(index == at as u32 && why.contains("scissor"), "{why}");
}

/// A depth-only pipeline of one sample drawn into a four-sample depth attachment: shared
/// validation compares samples only through colour targets.
#[test]
fn a_depth_only_sample_mismatch_is_refused() {
    let _serial = serial();
    let record = triangle_record();
    let mut frame = triangle_frame(record.reflection.key);
    let depth_usage = TextureUsage::RENDER_ATTACHMENT;
    let depth = texture(8, Format::Depth32Float, depth_usage, SampleCount::Four);
    frame
        .commands
        .insert(0, Command::CreateTexture(h(5), depth));
    frame
        .commands
        .insert(1, Command::CreateTextureView(h(5), h(5)));
    for c in &mut frame.commands {
        match c {
            Command::CreateRenderPipeline(_, d) => {
                d.fragment_entry = None;
                d.targets.clear();
                d.depth = Some(DepthState {
                    format: Format::Depth32Float,
                    write: true,
                    compare: Compare::GreaterEqual,
                    stencil: StencilState::default(),
                    bias_constant: 0,
                    bias_slope: Scalar::new(0.),
                });
            }
            Command::BeginRenderPass(p) => {
                p.colors.clear();
                p.depth = Some(DepthAttachment {
                    view: h(5),
                    load: DepthLoad::Clear(Scalar::new(0.)),
                    store: Store::Store,
                });
            }
            _ => {}
        }
    }
    frame
        .commands
        .retain(|c| !matches!(c, Command::ReadTexture { .. }));
    let at = index(&frame, |c| matches!(c, Command::Draw(..)));
    let (index, why) = reason(&frame, Some(record), Capabilities::default());
    assert!(
        index == at && why.contains("sample count mismatch"),
        "{why}"
    );
}

#[test]
fn resource_dimensions_past_the_runtime_limits_are_refused() {
    let _serial = serial();
    let mut array = texture(
        4,
        Format::Rgba8Unorm,
        TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_DST,
        SampleCount::One,
    );
    array.layers = 65_537;
    let frame = Frame {
        commands: vec![Command::CreateTexture(h(0), array)],
        bytes: vec![],
    };
    let (_, why) = reason(&frame, None, Capabilities::default());
    assert!(why.contains("texture limit"), "{why}");
    let frame = Frame {
        commands: vec![Command::CreateBuffer(
            h(0),
            BufferDesc {
                size: u64::MAX,
                usage: BufferUsage::VERTEX,
            },
        )],
        bytes: vec![],
    };
    let (_, why) = reason(&frame, None, Capabilities::default());
    assert!(why.contains("buffer limit"), "{why}");
}

/// The shader reads 16 bytes of its uniform; four are bound, from a larger buffer whose
/// constant buffer view would expose the rest.
#[test]
fn a_binding_below_the_reflected_minimum_is_refused() {
    let _serial = serial();
    let record = triangle_record();
    let mut frame = triangle_frame(record.reflection.key);
    for c in &mut frame.commands {
        if let Command::CreateBindGroup(_, _, entries) = c {
            entries[0].resource = BindingResource::Buffer(h(1), 0, 4);
        }
    }
    let at = index(&frame, |c| matches!(c, Command::Draw(..)));
    let (index, why) = reason(&frame, Some(record), Capabilities::default());
    assert!(index == at && why.contains("too small"), "{why}");
}

#[test]
fn a_binding_invisible_to_its_stage_is_refused() {
    let _serial = serial();
    let record = triangle_record();
    let mut frame = triangle_frame(record.reflection.key);
    for c in &mut frame.commands {
        if let Command::CreateBindGroupLayout(_, entries) = c {
            entries[0].visibility = Stages::Vertex;
        }
    }
    let at = index(&frame, |c| matches!(c, Command::CreateRenderPipeline(..)));
    let (index, why) = reason(&frame, Some(record), Capabilities::default());
    assert!(index == at && why.contains("not visible"), "{why}");
}

#[test]
fn a_plain_sampler_in_a_comparison_slot_is_refused() {
    let _serial = serial();
    let sampler = SamplerDesc {
        address: AddressMode::ClampToEdge,
        mag: Filter::Nearest,
        min: Filter::Nearest,
        mipmap: Filter::Nearest,
        compare: None,
    };
    let frame = Frame {
        commands: vec![
            Command::CreateSampler(h(0), sampler),
            Command::CreateBindGroupLayout(
                h(0),
                vec![BindingLayout {
                    binding: 0,
                    visibility: Stages::Fragment,
                    kind: BindingKind::ComparisonSampler,
                }],
            ),
            Command::CreateBindGroup(
                h(0),
                h(0),
                vec![Binding {
                    binding: 0,
                    resource: BindingResource::Sampler(h(0)),
                }],
            ),
        ],
        bytes: vec![],
    };
    let (at, why) = reason(&frame, None, Capabilities::default());
    assert!(at == 2 && why.contains("sampler kind"), "{why}");
}

#[test]
fn draw_spans_past_their_bound_slices_are_refused() {
    let _serial = serial();
    let record = triangle_record();
    // Four vertices from a buffer of three.
    let mut frame = triangle_frame(record.reflection.key);
    let draw = index(&frame, |c| matches!(c, Command::Draw(..))) as usize;
    frame.commands[draw] = Command::Draw(Span { start: 0, end: 4 }, Span { start: 0, end: 1 });
    let (at, why) = reason(&frame, Some(record.clone()), Capabilities::default());
    assert!(at as usize == draw && why.contains("vertex slice"), "{why}");
    // Three indices from a slice of one.
    let mut frame = triangle_frame(record.reflection.key);
    let index_buffer = BufferDesc {
        size: 4,
        usage: BufferUsage::INDEX,
    };
    frame
        .commands
        .insert(0, Command::CreateBuffer(h(7), index_buffer));
    let draw = index(&frame, |c| matches!(c, Command::Draw(..))) as usize;
    frame.commands[draw] =
        Command::DrawIndexed(Span { start: 0, end: 3 }, 0, Span { start: 0, end: 1 });
    frame.commands.insert(
        draw,
        Command::SetIndexBuffer(h(7), IndexFormat::Uint16, 0, 2),
    );
    let (at, why) = reason(&frame, Some(record.clone()), Capabilities::default());
    assert!(
        at as usize == draw + 1 && why.contains("index count"),
        "{why}"
    );
    // A first instance without the capability.
    let mut frame = triangle_frame(record.reflection.key);
    let draw = index(&frame, |c| matches!(c, Command::Draw(..))) as usize;
    frame.commands[draw] = Command::Draw(Span { start: 0, end: 3 }, Span { start: 1, end: 2 });
    let (at, why) = reason(&frame, Some(record), Capabilities::default());
    assert!(at as usize == draw && why.contains("BaseInstance"), "{why}");
    // Four instances from a per-instance buffer of three.
    let instanced = VertexLayout {
        stride: 8,
        step: VertexStep::Instance,
        attributes: vec![VertexAttribute {
            format: VertexFormat::Float32x2,
            offset: 0,
            location: 0,
        }],
    };
    let record = bake(TRIANGLE, &[vec![instanced.clone()]]);
    let mut frame = triangle_frame(record.reflection.key);
    for c in &mut frame.commands {
        if let Command::CreateRenderPipeline(_, d) = c {
            d.vertices = vec![instanced.clone()];
        }
    }
    let draw = index(&frame, |c| matches!(c, Command::Draw(..))) as usize;
    frame.commands[draw] = Command::Draw(Span { start: 0, end: 3 }, Span { start: 0, end: 4 });
    let (at, why) = reason(&frame, Some(record), Capabilities::default());
    assert!(at as usize == draw && why.contains("vertex slice"), "{why}");
}

const TWO_OUTPUTS: &str = "@vertex fn vs(@location(0) p: vec2f) -> @builtin(position) vec4f {
    return vec4f(p, 0., 1.);
}
struct Two { @location(0) a: vec4f, @location(1) b: vec4f }
@fragment fn fs() -> Two { return Two(vec4f(1.), vec4f(0.5)); }";

/// A fragment output no target takes is allowed and its report left unstored for that
/// pipeline alone; a native pipeline that drops a declared target is still reported.
#[test]
fn only_an_untaken_output_leaves_its_report_unstored() {
    let _serial = serial();
    let layout = VertexLayout {
        stride: 8,
        step: VertexStep::Vertex,
        attributes: vec![VertexAttribute {
            format: VertexFormat::Float32x2,
            offset: 0,
            location: 0,
        }],
    };
    let record = bake(TWO_OUTPUTS, &[vec![layout]]);
    let mut device = native(Capabilities::default());
    device.register_shaders(vec![record.clone()]).unwrap();
    replay(
        &mut device,
        SubmissionId(1),
        &triangle_frame(record.reflection.key),
    );
    assert_clean(device, "untaken output");
    let mut device = observed(Capabilities::default());
    device.register_shaders(vec![record.clone()]).unwrap();
    device.seed = Seed::DropNativeTarget;
    let mut frame = triangle_frame(record.reflection.key);
    for c in &mut frame.commands {
        if let Command::CreateRenderPipeline(_, d) = c {
            d.targets.push(d.targets[0].clone());
        }
    }
    let pass = index(&frame, |c| matches!(c, Command::BeginRenderPass(_))) as usize;
    frame.commands.truncate(pass);
    replay(&mut device, SubmissionId(1), &frame);
    let messages = device.take_debug_messages();
    assert!(
        messages.iter().any(|m| m.contains("(679)")),
        "a dropped target was not reported: {messages:?}"
    );
}

#[allow(dead_code)]
#[path = "../../../wgpu/tests/fixtures/refusals.rs"]
mod corpus;

/// Each malformed frame of the shared refusal corpus is refused by the validator's name,
/// making and recording nothing, and the others run (LLP 1187 D2, the validation duty).
#[test]
fn the_refusal_corpus_is_refused_by_name() {
    let _serial = serial();
    let cases = corpus::cases();
    for (i, c) in cases.iter().enumerate() {
        let (frames, records) = baked_frames(std::slice::from_ref(&c.frame));
        let mut device = native(Capabilities::default());
        device
            .register_shaders(records.into_iter().map(|(_, r)| r).collect())
            .unwrap();
        let id = SubmissionId(i as u64 + 1);
        device.submit(id, &frames[0]);
        device.wait_idle().unwrap();
        let body = device.poll().into_iter().find_map(|r| match r.body {
            ReplyBody::Refused(_) | ReplyBody::Committed | ReplyBody::Fault { .. } => Some(r.body),
            _ => None,
        });
        match (body, c.refusal) {
            (Some(ReplyBody::Committed), None) => {}
            (Some(ReplyBody::Refused(r)), Some(name)) => {
                assert!(r.reason.starts_with(name), "{}: {r:?}", c.name);
                assert_eq!((device.objects.len(), device.serial), (0, 0), "{}", c.name);
            }
            (body, want) => panic!("{}: {body:?} where {want:?} was due", c.name),
        }
        assert_clean(device, &c.name);
    }
    eprintln!("{} corpus frames as the validator names them", cases.len());
}

#[test]
fn a_viewport_outside_the_runtime_bounds_is_refused() {
    let _serial = serial();
    let record = triangle_record();
    let mut frame = triangle_frame(record.reflection.key);
    let at = index(&frame, |c| matches!(c, Command::SetPipeline(_))) as usize + 1;
    let viewport = Viewport {
        x: Scalar::new(40_000.),
        y: Scalar::new(0.),
        width: Scalar::new(8.),
        height: Scalar::new(8.),
        min_depth: Scalar::new(0.),
        max_depth: Scalar::new(1.),
    };
    frame.commands.insert(at, Command::SetViewport(viewport));
    let (index, why) = reason(&frame, Some(record), Capabilities::default());
    assert!(
        index == at as u32 && why.contains("viewport bounds"),
        "{why}"
    );
}

/// A pipeline over vertex layouts its record was not baked for, or naming an entry the record
/// lacks, and a pipeline layout past the root signature's size.
#[test]
fn a_pipeline_outside_its_record_or_root_signature_is_refused() {
    let _serial = serial();
    let record = triangle_record();
    let mut frame = triangle_frame(record.reflection.key);
    for c in &mut frame.commands {
        if let Command::CreateRenderPipeline(_, d) = c {
            d.vertices[0].stride = 12;
        }
    }
    let at = index(&frame, |c| matches!(c, Command::CreateRenderPipeline(..)));
    let (index, why) = reason(&frame, Some(record.clone()), Capabilities::default());
    assert!(index == at && why.contains("not baked"), "{why}");
    let mut frame = triangle_frame(record.reflection.key);
    let name = ByteRange {
        offset: frame.bytes.len() as u32,
        length: 2,
    };
    frame.bytes.extend_from_slice(b"vx");
    for c in &mut frame.commands {
        if let Command::CreateRenderPipeline(_, d) = c {
            d.vertex_entry = name;
        }
    }
    let (index, why) = reason(&frame, Some(record), Capabilities::default());
    assert!(index == at && why.contains("has no Vertex entry"), "{why}");
}

/// A root signature costs three words and one for each table its groups emit: 31 empty
/// groups (3 words) and 31 groups of views only (34) are made, and 31 groups of views and
/// samplers (65) are refused.
#[test]
fn root_signatures_are_counted_by_the_tables_they_hold() {
    let _serial = serial();
    let layout = |entries: Vec<BindingLayout>| Frame {
        commands: vec![
            Command::CreateBindGroupLayout(h(0), entries),
            Command::CreatePipelineLayout(h(0), vec![h(0); 31]),
        ],
        bytes: vec![],
    };
    let entry = |binding, kind| BindingLayout {
        binding,
        visibility: Stages::VertexFragment,
        kind,
    };
    for (name, entries) in [
        ("empty groups", vec![]),
        ("view groups", vec![entry(0, BindingKind::Uniform)]),
    ] {
        let mut device = native(Capabilities::default());
        replay(&mut device, SubmissionId(1), &layout(entries));
        assert_eq!(device.objects.len(), 2, "{name}");
        assert_clean(device, name);
    }
    let both = vec![
        entry(0, BindingKind::Uniform),
        entry(1, BindingKind::Sampler),
    ];
    let (index, why) = reason(&layout(both), None, Capabilities::default());
    assert!(index == 1 && why.contains("root signature limit"), "{why}");
}

#[test]
fn a_storage_binding_below_one_word_is_refused() {
    let _serial = serial();
    let frame = Frame {
        commands: vec![
            Command::CreateBuffer(
                h(0),
                BufferDesc {
                    size: 16,
                    usage: BufferUsage::STORAGE,
                },
            ),
            Command::CreateBindGroupLayout(
                h(0),
                vec![BindingLayout {
                    binding: 0,
                    visibility: Stages::Fragment,
                    kind: BindingKind::StorageRead,
                }],
            ),
            Command::CreateBindGroup(
                h(0),
                h(0),
                vec![Binding {
                    binding: 0,
                    resource: BindingResource::Buffer(h(0), 0, 2),
                }],
            ),
        ],
        bytes: vec![],
    };
    let (index, why) = reason(&frame, None, Capabilities::default());
    assert!(index == 2 && why.contains("below one word"), "{why}");
}
