#![cfg(not(target_arch = "wasm32"))]
//! Array textures on the device: a write lands in its layer, a view of an array is an
//! array view whatever its layer count, and the adapter's limit on layers is refused.
use exact_gpu_device::*;
use exact_gpu_wgpu::WgpuDevice;

const SHADER: &str = "@group(0) @binding(0) var t: texture_2d_array<f32>;
@group(0) @binding(1) var s: sampler;
@vertex fn v(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}
@fragment fn f(@builtin(position) p: vec4f) -> @location(0) vec4f {
    return textureSampleLevel(t, s, p.xy / 4.0, LAYER, 0.0);
}";

fn h<K>(index: u32) -> Handle<K> {
    Handle::new(index, 1)
}

fn desc(layers: u32, usage: TextureUsage) -> TextureDesc {
    TextureDesc {
        size: Size {
            width: 4,
            height: 4,
        },
        format: Format::Rgba8Unorm,
        usage,
        samples: SampleCount::One,
        layers,
    }
}

/// Writes a colour into each layer of an array of `layers`, then draws layer
/// `sampled` over a 4 by 4 target and reads it back.
fn frame(layers: u32, sampled: u32, shader: &str) -> Frame {
    let colours = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
    let mut bytes: Vec<u8> = shader.replace("LAYER", &sampled.to_string()).into();
    let source = ByteRange {
        offset: 0,
        length: bytes.len() as u32,
    };
    let entry = |name: &str, bytes: &mut Vec<u8>| {
        let offset = bytes.len() as u32;
        bytes.extend(name.as_bytes());
        ByteRange {
            offset,
            length: name.len() as u32,
        }
    };
    let (vertex, fragment) = (entry("v", &mut bytes), entry("f", &mut bytes));
    let sampled_usage = TextureUsage::COPY_DST | TextureUsage::TEXTURE_BINDING;
    let target_usage = TextureUsage::COPY_SRC | TextureUsage::RENDER_ATTACHMENT;
    let layout = |binding, kind| BindingLayout {
        binding,
        visibility: Stages::Fragment,
        kind,
    };
    let mut commands = vec![
        Command::CreateTexture(h(0), desc(layers, sampled_usage)),
        Command::CreateTexture(h(1), desc(0, target_usage)),
        Command::CreateTextureView(h(0), h(0)),
        Command::CreateTextureView(h(1), h(1)),
        Command::CreateSampler(
            h(0),
            SamplerDesc {
                address: AddressMode::ClampToEdge,
                mag: Filter::Nearest,
                min: Filter::Nearest,
                mipmap: Filter::Nearest,
                compare: None,
            },
        ),
        Command::CreateBindGroupLayout(
            h(0),
            vec![
                layout(0, BindingKind::TextureArray),
                layout(1, BindingKind::Sampler),
            ],
        ),
        Command::CreateBindGroup(
            h(0),
            h(0),
            vec![
                Binding {
                    binding: 0,
                    resource: BindingResource::Texture(h(0)),
                },
                Binding {
                    binding: 1,
                    resource: BindingResource::Sampler(h(0)),
                },
            ],
        ),
        Command::CreatePipelineLayout(h(0), vec![h(0)]),
        Command::CreateShaderModule(h(0), source, Capabilities::default()),
        Command::CreateRenderPipeline(
            h(0),
            PipelineDesc {
                layout: h(0),
                shader: h(0),
                vertex_entry: vertex,
                fragment_entry: Some(fragment),
                vertices: vec![],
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
            },
        ),
    ];
    for layer in 0..layers {
        let offset = bytes.len() as u32;
        for _ in 0..16 {
            bytes.extend(colours[layer as usize]);
        }
        let region = Rect {
            x: 0,
            y: 0,
            width: 4,
            height: 4,
        };
        let range = ByteRange { offset, length: 64 };
        commands.push(Command::WriteTexture(h(0), region, range, 16, layer));
    }
    commands.extend([
        Command::BeginRenderPass(PassDesc {
            colors: vec![ColorAttachment {
                view: h(1),
                resolve: None,
                load: ColorLoad::Clear([Scalar::new(0.0); 4]),
                store: Store::Store,
            }],
            depth: None,
            reads: vec![h(0)],
            pass: 0,
        }),
        Command::SetPipeline(h(0)),
        Command::SetBindGroup(0, h(0)),
        Command::Draw(Span { start: 0, end: 3 }, Span { start: 0, end: 1 }),
        Command::EndRenderPass,
        Command::ReadTexture {
            texture: h(1),
            into: 1,
        },
    ]);
    Frame { commands, bytes }
}

fn drawn(device: &mut WgpuDevice, layers: u32, sampled: u32) -> Result<Vec<u8>, String> {
    let pixels = submit(device, frame(layers, sampled, SHADER))?;
    let colours = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
    let wanted = colours[sampled as usize].repeat(16);
    match pixels == wanted {
        true => Ok(pixels),
        false => Err(format!("layer {sampled} drew {:?}", &pixels[..4])),
    }
}

/// Submits a frame and waits for its readback, or its refusal or fault.
fn submit(device: &mut WgpuDevice, frame: Frame) -> Result<Vec<u8>, String> {
    device.submit(SubmissionId(1), &frame);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        for reply in device.poll() {
            match reply.body {
                ReplyBody::Readback { bytes, .. } => return Ok(bytes),
                ReplyBody::Refused(r) => return Err(format!("{}: {}", r.command_index, r.reason)),
                ReplyBody::Fault { reason, .. } => return Err(reason),
                _ => {}
            }
        }
        assert!(std::time::Instant::now() < deadline, "readback deadline");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

fn device() -> Option<WgpuDevice> {
    match pollster::block_on(WgpuDevice::new(Capabilities::default())) {
        Ok(device) => Some(device),
        Err(error) => {
            eprintln!("NOT RUN: no adapter: {error}");
            None
        }
    }
}

/// Each layer of a three-layer array draws its own colour, and a one-layer array
/// binds where a shader declares an array.
fn layers_draw(seed: u8) -> Result<(), String> {
    for (layers, sampled) in [(3, 0), (3, 1), (3, 2), (1, 0)] {
        let Some(mut device) = device() else {
            return Ok(());
        };
        #[cfg(debug_assertions)]
        device.seed_layers(seed);
        let _ = seed;
        drawn(&mut device, layers, sampled)?;
    }
    Ok(())
}

fn mip_frame(seed: u8) -> Frame {
    let shader = SHADER
        .replace("p.xy / 4.0", "vec2f(2.25, 0.25)")
        .replace("LAYER, 0.0", "LAYER, 1.0");
    let mut frame = frame(2, 1, &shader);
    if let Command::CreateTexture(h, d) = &frame.commands[0] {
        frame.commands[0] = Command::CreateMipTexture(*h, d.clone(), 3);
    }
    for c in &mut frame.commands {
        if let Command::CreateSampler(_, d) = c {
            d.address = if seed == 2 {
                AddressMode::ClampToEdge
            } else {
                AddressMode::Repeat
            };
        }
    }
    let offset = frame.bytes.len() as u32;
    frame
        .bytes
        .extend([255, 0, 0, 255, 0, 255, 0, 255].repeat(2));
    let at = frame
        .commands
        .iter()
        .position(|c| matches!(c, Command::BeginRenderPass(_)))
        .unwrap();
    frame.commands.insert(
        at,
        Command::WriteTextureMip(
            h(0),
            Rect {
                x: 0,
                y: 0,
                width: 2,
                height: 2,
            },
            ByteRange { offset, length: 16 },
            8,
            1,
            if seed == 1 { 0 } else { 1 },
        ),
    );
    frame
}

#[test]
fn a_mip_is_sampled_from_its_layer_with_repeating_addressing() {
    let mut device = device().expect("a device for the mip check");
    assert_eq!(
        submit(&mut device, mip_frame(0)).unwrap(),
        [255, 0, 0, 255].repeat(16)
    );
}

#[test]
#[cfg(debug_assertions)]
fn writing_the_wrong_mip_or_clamping_the_sampler_is_refused_by_pixels() {
    for seed in [1, 2] {
        let mut device = device().expect("a device for the mip check");
        assert_ne!(
            submit(&mut device, mip_frame(seed)).unwrap(),
            [255, 0, 0, 255].repeat(16)
        );
    }
}

#[test]
fn each_layer_draws_what_was_written_into_it() {
    layers_draw(0).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_write_into_layer_zero_is_refused() {
    assert!(layers_draw(1).unwrap_err().contains(" drew "));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_plain_view_of_one_layer_is_refused() {
    let Some(mut device) = device() else {
        return;
    };
    drawn(&mut device, 1, 0).unwrap();
    let mut device = self::device().unwrap();
    device.seed_layers(2);
    assert!(drawn(&mut device, 1, 0).is_err());
}

#[test]
fn layers_past_the_adapter_limit_and_hostile_writes_are_refused_with_their_codes() {
    let Some(mut device) = device() else {
        return;
    };
    let usage = TextureUsage::COPY_DST | TextureUsage::TEXTURE_BINDING;
    let over = desc(u32::MAX, usage);
    let frame = Frame {
        commands: vec![Command::CreateTexture(h(0), over)],
        bytes: vec![],
    };
    let refused = submit(&mut device, frame).unwrap_err();
    assert!(
        refused.starts_with("0: texture array layers exceed the device's "),
        "{refused}"
    );
    let region = Rect {
        x: 0,
        y: 0,
        width: 4,
        height: 1,
    };
    let range = ByteRange {
        offset: 0,
        length: 16,
    };
    for (layer, x, code) in [
        (2, 0, "1: texture write layer"),
        (0, 1, "1: texture write bounds"),
    ] {
        let region = Rect {
            x,
            ..region.clone()
        };
        let frame = Frame {
            commands: vec![
                Command::CreateTexture(h(1), desc(2, usage)),
                Command::WriteTexture(h(1), region, range, 16, layer),
            ],
            bytes: vec![0; 16],
        };
        let refused = submit(&mut device, frame).unwrap_err();
        assert!(refused.starts_with(code), "{refused}");
    }
}
