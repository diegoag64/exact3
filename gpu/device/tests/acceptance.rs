use exact_gpu_device::*;
mod support;
// Each frame validated here is held to the check of every draw.
use support::validate;

fn buffer_frame(generation: u32) -> Frame {
    Frame {
        commands: vec![
            Command::CreateBuffer(
                Handle::new(0, generation),
                BufferDesc {
                    size: 1_048_576,
                    usage: BufferUsage::COPY_DST,
                },
            ),
            Command::WriteBuffer {
                buffer: Handle::new(0, generation),
                offset: 0,
                bytes: ByteRange {
                    offset: 0,
                    length: 4,
                },
            },
        ],
        bytes: vec![1, 2, 3, 4],
    }
}
fn refusal(frame: &Frame, table: &ResourceTable, index: u32, expected: &str) {
    let err = validate(frame, table).unwrap_err();
    assert_eq!(err.command_index, index);
    assert!(err.reason.contains(expected), "{err:?}");
    assert!(err.reason.contains("fix:"), "{err:?}");
}
#[test]
fn seeded_invalid_frames_report_exact_commands() {
    let table = ResourceTable::new(7, Capabilities::default());
    let good = buffer_frame(7);
    assert!(validate(&good, &table).is_ok());
    let mut bad = good.clone();
    bad.commands.swap(0, 1);
    refusal(&bad, &table, 0, "use before creation");
    refusal(&buffer_frame(6), &table, 0, "stale generation");
    bad = good.clone();
    bad.commands.remove(0);
    refusal(&bad, &table, 0, "unknown Buffer");
    bad = good.clone();
    bad.bytes.clear();
    refusal(&bad, &table, 1, "byte range");
    refusal(
        &Frame {
            commands: vec![
                Command::BeginRenderPass(PassDesc {
                    colors: vec![],
                    depth: None,
                    reads: vec![],
                    pass: 0,
                }),
                Command::Draw(Span { start: 0, end: 3 }, Span { start: 0, end: 1 }),
            ],
            bytes: vec![],
        },
        &table,
        1,
        "no pipeline",
    );
}
#[test]
fn malformed_wire_never_panics() {
    let frame = buffer_frame(7);
    let encoded = encode(&frame);
    assert_eq!(decode(&encoded).unwrap(), frame);
    for end in 0..encoded.len() {
        assert!(decode(&encoded[..end]).is_err());
    }
    for offset in [0, 4, 8, 12] {
        let mut bad = encoded.clone();
        bad[offset..offset + 4].fill(255);
        assert!(decode(&bad).is_err());
    }
    for n in 0..2048 {
        let bytes: Vec<_> = (0..n % 257)
            .map(|i| (i as u8).wrapping_mul(73).wrapping_add(n as u8))
            .collect();
        assert!(std::panic::catch_unwind(|| decode(&bytes)).is_ok());
    }
}
/// A frame of the version before texture layers: one `CreateTexture` and an arena of
/// four zero bytes, which read in the later layout would be a texture of four layers
/// and an empty arena. The ring's reader is held to the same file.
#[test]
fn a_frame_of_version_3_is_refused_as_a_version() {
    let hex = include_str!("../../ring/tests/frame-v3.hex").trim();
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect();
    assert_eq!(decode(&bytes), Err(DecodeError("magic or version")));
}
fn texture_frame(format: Format) -> Frame {
    let texture = Handle::new(0, 1);
    let view = Handle::new(0, 1);
    Frame {
        commands: vec![
            Command::CreateTexture(
                texture,
                TextureDesc {
                    size: Size {
                        width: 16,
                        height: 16,
                    },
                    format,
                    usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::TEXTURE_BINDING,
                    samples: SampleCount::One,
                    layers: 0,
                },
            ),
            Command::CreateTextureView(view, texture),
            Command::BeginRenderPass(PassDesc {
                colors: vec![ColorAttachment {
                    resolve: None,
                    view,
                    load: ColorLoad::Clear([Scalar::new(0.); 4]),
                    store: Store::Store,
                }],
                depth: None,
                reads: vec![],
                pass: 0,
            }),
            Command::EndRenderPass,
        ],
        bytes: vec![],
    }
}
#[test]
fn seeded_pass_reads_its_attachment() {
    let table = ResourceTable::new(1, Capabilities::default());
    let mut frame = texture_frame(Format::Rgba8Unorm);
    assert!(validate(&frame, &table).is_ok());
    if let Command::BeginRenderPass(pass) = &mut frame.commands[2] {
        pass.reads.push(Handle::new(0, 1));
    }
    refusal(&frame, &table, 2, "samples what it writes");
}
#[test]
fn seeded_depth_format_is_used_as_colour() {
    refusal(
        &texture_frame(Format::Depth32Float),
        &ResourceTable::new(1, Capabilities::default()),
        2,
        "attachment format",
    );
}
#[test]
fn seeded_ungranted_shader_capability() {
    let frame = Frame {
        commands: vec![Command::CreateShaderModule(
            Handle::new(0, 1),
            ByteRange {
                offset: 0,
                length: 0,
            },
            Capabilities::SHADER_F16,
        )],
        bytes: vec![],
    };
    refusal(
        &frame,
        &ResourceTable::new(1, Capabilities::default()),
        0,
        "ungranted",
    );
    assert!(validate(&frame, &ResourceTable::new(1, Capabilities::SHADER_F16)).is_ok());
}
#[test]
fn seeded_retired_handle_is_recreated() {
    let mut frame = buffer_frame(7);
    frame
        .commands
        .push(Command::Destroy(Kind::Buffer, Handle::new(0, 7)));
    let mut table = ResourceTable::new(7, Capabilities::default());
    table.commit(validate(&frame, &table).unwrap());
    refusal(&buffer_frame(7), &table, 0, "retired handle");
    let write = Frame {
        commands: vec![frame.commands[1].clone()],
        bytes: vec![0; 4],
    };
    refusal(&write, &table, 0, "unknown Buffer");
}
#[test]
fn three_present_contracts_validate_without_gpu_objects() {
    let mut frame = texture_frame(Format::Rgba8Unorm);
    let h = Handle::new(0, 1);
    let image = CompletedImage {
        texture: h,
        adapter: AdapterIdentity {
            backend: 2,
            vendor: 0,
            device: 0,
        },
        format: Format::Rgba8Unorm,
        size: Size {
            width: 16,
            height: 16,
        },
        generation: 1,
        producer_completion: 1,
        consumer_release: 2,
    };
    frame.commands.extend([
        Command::Present {
            target: PresentTarget::Surface {
                surface: SurfaceId(0),
                texture: h,
            },
        },
        Command::Present {
            target: PresentTarget::SharedTexture(h),
        },
        Command::Present {
            target: PresentTarget::CompletedImage(image.clone()),
        },
    ]);
    let mut table =
        ResourceTable::new(1, Capabilities::default()).with_adapter(image.adapter.clone());
    table.attach(SurfaceId(0));
    assert!(validate(&frame, &table).is_ok());
    let mut wrong_adapter = image.clone();
    wrong_adapter.adapter.vendor = 1;
    frame.commands[6] = Command::Present {
        target: PresentTarget::CompletedImage(wrong_adapter),
    };
    refusal(&frame, &table, 6, "completed image contract");
    let mut bad = image;
    bad.generation = 0;
    frame.commands[6] = Command::Present {
        target: PresentTarget::CompletedImage(bad),
    };
    refusal(&frame, &table, 6, "completed image contract");
}
#[test]
fn lifecycle_rest_retains_resize_and_recovery_state() {
    let mut life = Lifecycle::new(3);
    life.apply(Event::Attach(
        Size {
            width: 1,
            height: 1,
        },
        Scalar::new(1.),
    ))
    .unwrap();
    assert_eq!(life.apply(Event::Rest).unwrap(), Action::None);
    assert_eq!(
        life.apply(Event::Resize(
            Size {
                width: 2,
                height: 2
            },
            Scalar::new(2.)
        ))
        .unwrap(),
        Action::None
    );
    assert!(life.apply(Event::Capture).is_err());
    life.apply(Event::Lose).unwrap();
    life.apply(Event::Recover).unwrap();
    assert!(life.state().resting);
    assert_eq!(
        life.apply(Event::Wake).unwrap(),
        Action::Configure {
            size: Size {
                width: 2,
                height: 2
            },
            scale: Scalar::new(2.)
        }
    );
}

#[test]
fn a_pipeline_recording_of_version_four_is_refused() {
    let digits: String = include_str!("../../ring/tests/frame-v4.hex")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let bytes: Vec<_> = (0..digits.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&digits[at..at + 2], 16).unwrap())
        .collect();
    let end = bytes[8..]
        .windows(8)
        .position(|w| w == &bytes[..8])
        .unwrap()
        + 8;
    assert_eq!(decode(&bytes[..end]), Err(DecodeError("magic or version")));
}
