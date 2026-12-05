//! Compute pass, storage-binding, mip-view, and ReadBuffer validation & seeded checks (LLP 1187.002).
use exact_gpu_device::*;

fn push_bytes(frame: &mut Frame, text: &[u8]) -> ByteRange {
    let offset = frame.bytes.len() as u32;
    frame.bytes.extend_from_slice(text);
    ByteRange {
        offset,
        length: text.len() as u32,
    }
}

fn h<K>(i: u32) -> Handle<K> {
    Handle::new(i, 1)
}

#[test]
fn compute_pass_subresource_mip_views_and_read_buffer_validate() {
    let table = ResourceTable::new(1, Capabilities::default());
    let mut frame = Frame {
        commands: Vec::new(),
        bytes: Vec::new(),
    };
    let wgsl = push_bytes(&mut frame, b"@compute @workgroup_size(1) fn main() {}");
    let entry = push_bytes(&mut frame, b"main");

    // Create 2-mip R32Float texture (4x4 -> 2x2), read mip 0 and write mip 1 in one compute pass!
    frame.commands.extend([
        Command::CreateMipTexture(
            h(0),
            TextureDesc {
                size: Size {
                    width: 4,
                    height: 4,
                },
                format: Format::R32Float,
                usage: TextureUsage::TEXTURE_BINDING | TextureUsage::STORAGE_BINDING,
                samples: SampleCount::One,
                layers: 0,
            },
            2,
        ),
        Command::CreateTextureViewMip {
            handle: h(0),
            texture: h(0),
            base_mip: 0,
            mip_count: 1,
        },
        Command::CreateTextureViewMip {
            handle: h(1),
            texture: h(0),
            base_mip: 1,
            mip_count: 1,
        },
        Command::CreateBuffer(
            h(0),
            BufferDesc {
                size: 64,
                usage: BufferUsage::STORAGE | BufferUsage::COPY_SRC,
            },
        ),
        Command::CreateBuffer(
            h(1),
            BufferDesc {
                size: 16,
                usage: BufferUsage::INDIRECT,
            },
        ),
        Command::CreateShaderModule(h(0), wgsl, Capabilities::default()),
        Command::CreateBindGroupLayout(
            h(0),
            vec![
                BindingLayout {
                    binding: 0,
                    visibility: Stages::Compute,
                    kind: BindingKind::TextureUnfilterable,
                },
                BindingLayout {
                    binding: 1,
                    visibility: Stages::Compute,
                    kind: BindingKind::StorageTextureWriteR32Float,
                },
                BindingLayout {
                    binding: 2,
                    visibility: Stages::Compute,
                    kind: BindingKind::StorageReadWrite,
                },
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
                    resource: BindingResource::Texture(h(1)),
                },
                Binding {
                    binding: 2,
                    resource: BindingResource::Buffer(h(0), 0, 64),
                },
            ],
        ),
        Command::CreatePipelineLayout(h(0), vec![h(0)]),
        Command::CreateComputePipeline(
            h(0),
            ComputePipelineDesc {
                layout: h(0),
                shader: h(0),
                entry,
            },
        ),
        Command::BeginComputePass(ComputePassDesc {
            reads: vec![h(0)],
            writes: vec![h(1)],
            pass: 1,
        }),
        Command::SetComputePipeline(h(0)),
        Command::SetComputeBindGroup(0, h(0)),
        Command::DispatchWorkgroups(2, 2, 1),
        Command::DispatchWorkgroupsIndirect(h(1), 0),
        Command::EndComputePass,
        Command::ReadBuffer {
            buffer: h(0),
            offset: 0,
            size: 64,
            into: 9,
        },
    ]);

    let changes = validate(&frame, &table).expect("valid compute frame");
    // Wire round-trip check including CreateComputePipeline entry ByteRange.
    let encoded = encode(&frame);
    assert_eq!(decode(&encoded).unwrap(), frame);
    let mut t2 = table.clone();
    t2.commit(changes);
}

#[test]
fn seeded_compute_ordering_hazards_and_format_refusals() {
    let table = ResourceTable::new(1, Capabilities::default());

    // 1. Dispatch outside compute pass refused with compute pass ordering BEFORE pipeline check!
    let outside = Frame {
        commands: vec![Command::DispatchWorkgroups(1, 1, 1)],
        bytes: Vec::new(),
    };
    let err = validate(&outside, &table).unwrap_err();
    assert!(
        err.reason.contains("compute pass ordering"),
        "got {}",
        err.reason
    );

    // 2. Unclosed compute pass refused.
    let unclosed = Frame {
        commands: vec![Command::BeginComputePass(ComputePassDesc {
            reads: Vec::new(),
            writes: Vec::new(),
            pass: 0,
        })],
        bytes: Vec::new(),
    };
    assert!(
        validate(&unclosed, &table)
            .unwrap_err()
            .reason
            .contains("unclosed compute pass")
    );

    // 3. Rg16Float is NOT storage-capable in core WebGPU -> refused.
    let rg16_storage = Frame {
        commands: vec![Command::CreateTexture(
            h(0),
            TextureDesc {
                size: Size {
                    width: 4,
                    height: 4,
                },
                format: Format::Rg16Float,
                usage: TextureUsage::STORAGE_BINDING,
                samples: SampleCount::One,
                layers: 0,
            },
        )],
        bytes: Vec::new(),
    };
    assert!(
        validate(&rg16_storage, &table)
            .unwrap_err()
            .reason
            .contains("storage texture descriptor")
    );

    // 4. Overflowing CreateTextureViewMip (base_mip = u32::MAX, mip_count = 1) safely refused.
    let overflow_mip = Frame {
        commands: vec![
            Command::CreateTexture(
                h(0),
                TextureDesc {
                    size: Size {
                        width: 4,
                        height: 4,
                    },
                    format: Format::R32Float,
                    usage: TextureUsage::TEXTURE_BINDING,
                    samples: SampleCount::One,
                    layers: 0,
                },
            ),
            Command::CreateTextureViewMip {
                handle: h(0),
                texture: h(0),
                base_mip: u32::MAX,
                mip_count: 1,
            },
        ],
        bytes: Vec::new(),
    };
    assert!(
        validate(&overflow_mip, &table)
            .unwrap_err()
            .reason
            .contains("texture mip view range")
    );

    // 5. Same (texture, mip) in both reads and writes of a compute pass -> hazard refused.
    let hazard = Frame {
        commands: vec![
            Command::CreateTexture(
                h(0),
                TextureDesc {
                    size: Size {
                        width: 4,
                        height: 4,
                    },
                    format: Format::R32Float,
                    usage: TextureUsage::TEXTURE_BINDING | TextureUsage::STORAGE_BINDING,
                    samples: SampleCount::One,
                    layers: 0,
                },
            ),
            Command::CreateTextureViewMip {
                handle: h(0),
                texture: h(0),
                base_mip: 0,
                mip_count: 1,
            },
            Command::BeginComputePass(ComputePassDesc {
                reads: vec![h(0)],
                writes: vec![h(0)],
                pass: 0,
            }),
            Command::EndComputePass,
        ],
        bytes: Vec::new(),
    };
    assert!(
        validate(&hazard, &table)
            .unwrap_err()
            .reason
            .contains("compute pass read/write hazard")
    );

    // 6. StorageReadWrite declared in Fragment stage -> refused.
    let bad_stage = Frame {
        commands: vec![Command::CreateBindGroupLayout(
            h(0),
            vec![BindingLayout {
                binding: 0,
                visibility: Stages::Fragment,
                kind: BindingKind::StorageReadWrite,
            }],
        )],
        bytes: Vec::new(),
    };
    assert!(
        validate(&bad_stage, &table)
            .unwrap_err()
            .reason
            .contains("compute binding stage")
    );

    // 7. ReadBuffer with unaligned offset or missing COPY_SRC -> refused.
    let bad_read = Frame {
        commands: vec![
            Command::CreateBuffer(
                h(0),
                BufferDesc {
                    size: 16,
                    usage: BufferUsage::STORAGE,
                },
            ),
            Command::ReadBuffer {
                buffer: h(0),
                offset: 0,
                size: 16,
                into: 1,
            },
        ],
        bytes: Vec::new(),
    };
    assert!(
        validate(&bad_read, &table)
            .unwrap_err()
            .reason
            .contains("buffer usage or bounds")
    );
}
