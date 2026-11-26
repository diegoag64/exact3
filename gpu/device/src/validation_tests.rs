use super::*;

#[test]
#[cfg(debug_assertions)]
fn mip_levels_and_each_write_are_bounded() {
    let texture = Handle::new(0, 1);
    let mut frame = Frame {
        commands: vec![
            Command::CreateMipTexture(
                texture,
                TextureDesc {
                    size: Size {
                        width: 8,
                        height: 8,
                    },
                    format: Format::Rgba8UnormSrgb,
                    usage: TextureUsage::COPY_DST | TextureUsage::TEXTURE_BINDING,
                    samples: SampleCount::One,
                    layers: 2,
                },
                4,
            ),
            Command::WriteTextureMip(
                texture,
                Rect {
                    x: 0,
                    y: 0,
                    width: 2,
                    height: 2,
                },
                ByteRange {
                    offset: 0,
                    length: 16,
                },
                8,
                1,
                2,
            ),
        ],
        bytes: vec![128; 16],
    };
    let table = ResourceTable::new(1, Capabilities::default());
    assert!(validate(&frame, &table).is_ok());
    for (mip, width, layer) in [(4, 1, 0), (2, 3, 0), (2, 2, 2)] {
        frame.commands[1] = Command::WriteTextureMip(
            texture,
            Rect {
                x: 0,
                y: 0,
                width,
                height: 1,
            },
            ByteRange {
                offset: 0,
                length: 16,
            },
            16,
            layer,
            mip,
        );
        assert!(validate(&frame, &table).is_err());
    }
}
fn retained(n: u32) -> ResourceTable {
    let mut table = ResourceTable::new(1, Capabilities::default());
    let frame = Frame {
        commands: (0..n)
            .map(|i| {
                Command::CreateBuffer(
                    Handle::new(i, 1),
                    BufferDesc {
                        size: 4,
                        usage: BufferUsage::COPY_DST,
                    },
                )
            })
            .collect(),
        bytes: vec![],
    };
    table.commit(validate(&frame, &table).unwrap());
    table
}
/// Work is counted in development builds only.
#[cfg(debug_assertions)]
fn work(clone_retained: bool) -> bool {
    let mut accepted = true;
    for n in [100, 6400] {
        let mut table = retained(n);
        for retired in [false, true] {
            if retired {
                let frame = Frame {
                    commands: (1..n)
                        .map(|i| Command::Destroy(Kind::Buffer, Handle::new(i, 1)))
                        .collect(),
                    bytes: vec![],
                };
                table.commit(validate(&frame, &table).unwrap());
            }
            for write in [false, true] {
                let frame = Frame {
                    commands: if write {
                        vec![Command::WriteBuffer {
                            buffer: Handle::new(0, 1),
                            offset: 0,
                            bytes: ByteRange {
                                offset: 0,
                                length: 4,
                            },
                        }]
                    } else {
                        vec![]
                    },
                    bytes: vec![0; 4],
                };
                let start = std::time::Instant::now();
                let delta = validate_inner(&frame, &table, clone_retained, false).unwrap();
                let count = delta.entries_visited();
                let bound = u64::from(write);
                eprintln!(
                    "TABLE n={n} retired={retired} write={write} visited={count} bound={bound} elapsed={:?}",
                    start.elapsed()
                );
                accepted &= count <= bound;
                table.commit(delta);
            }
        }
    }
    accepted
}
#[cfg(debug_assertions)]
#[test]
fn validation_work_follows_commands() {
    assert!(work(false));
}
#[cfg(debug_assertions)]
#[test]
fn seeded_validator_clones_retained_table() {
    assert!(!work(true));
}
#[test]
fn seeded_validator_skips_buffer_bounds() {
    let table = retained(1);
    let frame = Frame {
        commands: vec![Command::WriteBuffer {
            buffer: Handle::new(0, 1),
            offset: 4,
            bytes: ByteRange {
                offset: 0,
                length: 4,
            },
        }],
        bytes: vec![0; 4],
    };
    let accepts = |result: Result<ResourceChanges, Refusal>| matches!(result, Err(e) if e.command_index==0 && e.reason.contains("bounds"));
    assert!(accepts(validate_inner(&frame, &table, false, false)));
    assert!(!accepts(validate_inner(&frame, &table, false, true)));
}
/// A frame with a two-layer 4 by 4 array and a plain texture, then `rest`.
fn layered(rest: Vec<Command>) -> Frame {
    let desc = |layers| TextureDesc {
        size: Size {
            width: 4,
            height: 4,
        },
        format: Format::Rgba8Unorm,
        usage: TextureUsage::COPY_DST | TextureUsage::TEXTURE_BINDING,
        samples: SampleCount::One,
        layers,
    };
    let mut commands = vec![
        Command::CreateTexture(Handle::new(0, 1), desc(2)),
        Command::CreateTexture(Handle::new(1, 1), desc(0)),
        Command::CreateTextureView(Handle::new(0, 1), Handle::new(0, 1)),
        Command::CreateTextureView(Handle::new(1, 1), Handle::new(1, 1)),
    ];
    commands.extend(rest);
    Frame {
        commands,
        bytes: vec![0; 64],
    }
}
fn write(texture: u32, x: u32, width: u32, layer: u32) -> Command {
    let region = Rect {
        x,
        y: 0,
        width,
        height: 1,
    };
    let bytes = ByteRange {
        offset: 0,
        length: width * 4,
    };
    Command::WriteTexture(Handle::new(texture, 1), region, bytes, width * 4, layer)
}
fn bound(view: u32, kind: BindingKind) -> Vec<Command> {
    let entry = BindingLayout {
        binding: 0,
        visibility: Stages::Fragment,
        kind,
    };
    let binding = Binding {
        binding: 0,
        resource: BindingResource::Texture(Handle::new(view, 1)),
    };
    vec![
        Command::CreateBindGroupLayout(Handle::new(0, 1), vec![entry]),
        Command::CreateBindGroup(Handle::new(0, 1), Handle::new(0, 1), vec![binding]),
    ]
}
/// Each hostile layer command, its refusal's command index and code; `None` where it is accepted.
pub(crate) fn layer_cases() -> Vec<(Frame, Option<(u32, &'static str)>)> {
    let array = |layers, usage| {
        let desc = TextureDesc {
            size: Size {
                width: 4,
                height: 4,
            },
            format: Format::Rgba8Unorm,
            usage,
            samples: SampleCount::One,
            layers,
        };
        layered(vec![Command::CreateTexture(Handle::new(2, 1), desc)])
    };
    let sampled = TextureUsage::TEXTURE_BINDING;
    vec![
        (layered(vec![write(0, 0, 4, 1)]), None),
        (
            layered(vec![write(0, 0, 4, 2)]),
            Some((4, "texture write layer")),
        ),
        (
            layered(vec![write(1, 0, 4, 1)]),
            Some((4, "texture write layer")),
        ),
        (
            layered(vec![write(0, 1, 4, 1)]),
            Some((4, "texture write bounds")),
        ),
        (layered(bound(0, BindingKind::TextureArray)), None),
        (
            layered(bound(0, BindingKind::Texture)),
            Some((5, "texture dimension")),
        ),
        (
            layered(bound(1, BindingKind::TextureArray)),
            Some((5, "texture dimension")),
        ),
        (
            array(1, sampled | TextureUsage::RENDER_ATTACHMENT),
            Some((4, "array texture")),
        ),
        (array(1, sampled), None),
    ]
}
fn layers_refused(skip: bool) -> Result<(), String> {
    for (i, (frame, expected)) in layer_cases().into_iter().enumerate() {
        let table = ResourceTable::new(1, Capabilities::default());
        let found = validate_inner(&frame, &table, false, skip)
            .err()
            .map(|r| (r.command_index, r.reason));
        let same = match (&found, expected) {
            (None, None) => true,
            (Some((at, reason)), Some((index, code))) => *at == index && reason.starts_with(code),
            _ => false,
        };
        if !same {
            return Err(format!("case {i}: {found:?}, expected {expected:?}"));
        }
    }
    Ok(())
}
#[test]
fn hostile_layer_commands_are_refused_with_their_codes() {
    layers_refused(false).unwrap();
}
#[test]
fn seeded_validator_skips_layer_bounds() {
    assert!(
        layers_refused(true)
            .unwrap_err()
            .contains("texture write layer")
    );
}
