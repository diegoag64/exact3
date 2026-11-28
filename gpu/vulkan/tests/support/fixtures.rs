use exact_gpu_device::*;
fn scene(generation: u32) -> Frame {
    let mut frame = exact_gpu_web_fixture::scene(generation);
    let Command::Present {
        target: PresentTarget::Surface { texture, .. },
    } = frame
        .commands
        .last_mut()
        .expect("fixture presents after readback")
    else {
        panic!("fixture surface presentation");
    };
    let texture = *texture;
    *frame.commands.last_mut().unwrap() = Command::Present {
        target: PresentTarget::SharedTexture(texture),
    };
    for c in &mut frame.commands {
        if let Command::CreateTexture(h, d) = c
            && *h == texture
        {
            d.usage = d.usage | TextureUsage::TEXTURE_BINDING;
        }
    }
    frame
}
#[allow(dead_code)]
#[path = "../../../wgpu/tests/fixtures/arrays.rs"]
mod arrays;
#[allow(dead_code)]
#[path = "../../../wgpu/tests/fixtures/blend_constant.rs"]
pub mod blend_constant;
#[allow(dead_code)]
#[path = "../../../wgpu/tests/fixtures/copy_texture.rs"]
pub mod copy_texture;
#[allow(dead_code)]
#[path = "../../../wgpu/tests/fixtures/render_modes.rs"]
mod modes;
#[allow(dead_code)]
#[path = "../../../wgpu/tests/fixtures/packed_upload.rs"]
mod packed;

pub struct Case {
    pub name: &'static str,
    pub frames: Vec<Frame>,
    pub capabilities: Capabilities,
    pub bytes: usize,
    pub direct: Option<Command>,
}

pub fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    let mut one = |name, frame, bytes| {
        out.push(Case {
            name,
            frames: vec![frame],
            capabilities: Capabilities::default(),
            bytes,
            direct: None,
        })
    };
    one("instanced quads", scene(1), 256 * 256 * 4);
    one("blend constant", blend_constant::frame(), 256);
    one("texture copies", copy_texture::frame(), 512);
    one(
        "four-sample resolve",
        modes::frame(SampleCount::Four, false, false),
        256,
    );
    one(
        "depth only",
        modes::frame(SampleCount::One, true, false),
        256,
    );
    one(
        "indexed strip",
        modes::frame(SampleCount::One, false, true),
        256,
    );
    one("slope bias", modes::biased(0, 1.), 256);
    one("constant bias", modes::biased(16_777_216, 0.), 256);
    one("no bias", modes::biased(0, 0.), 256);
    one("array texture", arrays::frame(3, 2, arrays::SHADER), 64);
    one("mip sampling", arrays::mip_frame(0), 64);
    one("linear mip sampling", linear_mip(), 64);
    for (name, layer, mip) in [
        ("zero layer 0 mip 0", 0, 0),
        ("zero layer 0 mip 1", 0, 1),
        ("zero layer 0 mip 2", 0, 2),
        ("zero layer 1 mip 0", 1, 0),
        ("zero layer 1 mip 1", 1, 1),
        ("zero layer 1 mip 2", 1, 2),
    ] {
        one(name, unwritten_array_mip(layer, mip), 64);
    }
    one("indexed strip with offset", strip_offset(), 256);
    one("repeated and changed binds", rebind(), 256 * 256 * 4);
    one("same group at a changed slot", rebind_slot(), 256 * 256 * 4);
    one("changed render pipeline", pipeline_change(), 256 * 256 * 4);
    one("depth state disabled after enabled", depth_switch(), 256);
    for (name, src, dst, cull) in [
        (
            "premultiplied blend",
            BlendFactor::One,
            BlendFactor::OneMinusSrcAlpha,
            Cull::Back,
        ),
        (
            "destination blend",
            BlendFactor::Zero,
            BlendFactor::OneMinusSrcAlpha,
            Cull::None,
        ),
        (
            "additive blend",
            BlendFactor::One,
            BlendFactor::One,
            Cull::None,
        ),
        (
            "front face culled",
            BlendFactor::One,
            BlendFactor::Zero,
            Cull::Front,
        ),
    ] {
        one(name, blend(src, dst, cull), 256);
    }
    for (name, format) in [
        ("rgba", Format::Rgba8Unorm),
        ("srgb rgba", Format::Rgba8UnormSrgb),
        ("bgra", Format::Bgra8Unorm),
        ("srgb bgra", Format::Bgra8UnormSrgb),
        ("red", Format::R8Unorm),
        ("half", Format::Rgba16Float),
    ] {
        one(
            name,
            pitched(format),
            (6 * format.bytes_per_pixel()) as usize,
        );
    }
    let mut indirect = scene(1);
    let h = Handle::new(7, 1);
    let offset = indirect.bytes.len() as u32;
    indirect
        .bytes
        .extend([6u32, 50, 0, 50].into_iter().flat_map(u32::to_le_bytes));
    indirect.commands.splice(
        0..0,
        [
            Command::CreateBuffer(
                h,
                BufferDesc {
                    size: 16,
                    usage: BufferUsage::COPY_DST | BufferUsage::INDIRECT,
                },
            ),
            Command::WriteBuffer {
                buffer: h,
                offset: 0,
                bytes: ByteRange { offset, length: 16 },
            },
        ],
    );
    let draw = indirect
        .commands
        .iter_mut()
        .find(|c| matches!(c, Command::Draw(..)))
        .unwrap();
    *draw = Command::DrawIndirect(h, 0);
    let dispatch = indirect
        .commands
        .iter()
        .position(|c| matches!(c, Command::DrawIndirect(..)))
        .unwrap();
    let mut direct = indirect.clone();
    direct.commands[dispatch] = Command::Draw(
        Span { start: 0, end: 6 },
        Span {
            start: 50,
            end: 100,
        },
    );
    let mut indexed_indirect = strip_offset();
    let index_args = Handle::new(9, 1);
    let len = indexed_indirect.bytes.len() as u32;
    indexed_indirect.bytes.extend(
        [4u32, 1, 1, u32::MAX, 0]
            .into_iter()
            .flat_map(u32::to_le_bytes),
    );
    indexed_indirect.commands.splice(
        0..0,
        [
            Command::CreateBuffer(
                index_args,
                BufferDesc {
                    size: 20,
                    usage: BufferUsage::COPY_DST | BufferUsage::INDIRECT,
                },
            ),
            Command::WriteBuffer {
                buffer: index_args,
                offset: 0,
                bytes: ByteRange {
                    offset: len,
                    length: 20,
                },
            },
        ],
    );
    *indexed_indirect
        .commands
        .iter_mut()
        .find(|c| matches!(c, Command::DrawIndexed(..)))
        .unwrap() = Command::DrawIndexedIndirect(index_args, 0);
    for (name, frame, capabilities, bytes, direct) in [
        (
            "indirect first instance",
            indirect,
            Capabilities::INDIRECT_FIRST_INSTANCE,
            256 * 256 * 4,
            Some(direct.commands[dispatch].clone()),
        ),
        (
            "direct first instance",
            direct,
            Capabilities::BASE_INSTANCE,
            256 * 256 * 4,
            None,
        ),
        (
            "indexed indirect strip",
            indexed_indirect,
            Capabilities::INDIRECT_FIRST_INSTANCE,
            256,
            Some(Command::DrawIndexed(
                Span { start: 1, end: 5 },
                -1,
                Span { start: 0, end: 1 },
            )),
        ),
    ] {
        out.push(Case {
            name,
            frames: vec![frame],
            capabilities,
            bytes,
            direct,
        });
    }

    let mut data = packed::base_bytes(packed::RECORDS);
    let full = Frame {
        commands: vec![Command::WriteBuffer {
            buffer: Handle::new(0, 1),
            offset: 0,
            bytes: ByteRange {
                offset: 0,
                length: data.len() as u32,
            },
        }],
        bytes: data.clone(),
    };
    let dirty = packed::half_dirty_frame(
        Handle::new(0, 1),
        packed::RECORDS,
        2,
        &[0, 100, 100, 63_998],
        &mut data,
    );
    let mut all_records = Frame {
        commands: vec![],
        bytes: vec![],
    };
    let mut record = [0; packed::RECORD_BYTES];
    for index in 0..packed::RECORDS {
        packed::fill_record(&mut record, index, 9);
        let at = all_records.bytes.len() as u32;
        all_records.commands.push(Command::WriteBuffer {
            buffer: Handle::new(0, 1),
            offset: at.into(),
            bytes: ByteRange {
                offset: at,
                length: record.len() as u32,
            },
        });
        all_records.bytes.extend_from_slice(&record);
    }
    out.push(Case {
        name: "packed uploads",
        frames: vec![
            packed::setup(1, packed::RECORDS),
            full,
            dirty,
            packed::draw(1, Handle::new(0, 1), 1),
            all_records,
            packed::draw(1, Handle::new(0, 1), 2),
        ],
        capabilities: Capabilities::default(),
        bytes: 2 * data.len(),
        direct: None,
    });
    out
}

fn linear_mip() -> Frame {
    let mut frame = arrays::mip_frame(0);
    let at = frame.bytes.windows(4).position(|w| w == b"2.25").unwrap();
    frame.bytes[at..at + 4].copy_from_slice(b"2.50");
    for c in &mut frame.commands {
        if let Command::CreateSampler(_, d) = c {
            d.mag = Filter::Linear;
            d.min = Filter::Linear;
            d.mipmap = Filter::Linear;
        }
    }
    frame
}

fn unwritten_array_mip(layer: u32, mip: u32) -> Frame {
    let shader = arrays::SHADER.replace("LAYER, 0.0", &format!("LAYER, {mip}.0"));
    let mut frame = arrays::frame(2, layer, &shader);
    if let Command::CreateTexture(h, d) = &frame.commands[0] {
        frame.commands[0] = Command::CreateMipTexture(*h, d.clone(), 3);
    }
    frame
        .commands
        .retain(|c| !matches!(c, Command::WriteTexture(..)));
    frame
}

fn strip_offset() -> Frame {
    let mut frame = modes::frame(SampleCount::One, false, true);
    let offset = frame.bytes.len() as u32;
    frame.bytes.extend(
        [99u32, 99, 1, 2, 3, 4]
            .into_iter()
            .flat_map(u32::to_le_bytes),
    );
    for c in &mut frame.commands {
        match c {
            Command::CreateBuffer(_, d) => d.size = 24,
            Command::WriteBuffer { bytes, .. } => *bytes = ByteRange { offset, length: 24 },
            Command::CreateRenderPipeline(_, d) => d.strip_index = Some(IndexFormat::Uint32),
            Command::SetIndexBuffer(_, fmt, off, size) => {
                *fmt = IndexFormat::Uint32;
                *off = 4;
                *size = 20;
            }
            Command::DrawIndexed(span, base, _) => {
                *span = Span { start: 1, end: 5 };
                *base = -1;
            }
            _ => {}
        }
    }
    frame
}

fn rebind() -> Frame {
    use Command::*;
    let mut frame = scene(1);
    let (layout, mut entries) = frame
        .commands
        .iter()
        .find_map(|c| match c {
            CreateBindGroup(_, layout, entries) => Some((*layout, entries.clone())),
            _ => None,
        })
        .unwrap();
    let buffer = Handle::new(90, 1);
    let inactive = Handle::new(90, 1);
    let active = Handle::new(0, 1);
    entries[0].resource = BindingResource::Buffer(buffer, 0, 16);
    let begin = frame
        .commands
        .iter()
        .position(|c| matches!(c, BeginRenderPass(_)))
        .unwrap();
    frame.commands.splice(
        begin..begin,
        [
            CreateBuffer(
                buffer,
                BufferDesc {
                    size: 16,
                    usage: BufferUsage::UNIFORM,
                },
            ),
            CreateBindGroup(inactive, layout, entries),
        ],
    );
    let draw = frame
        .commands
        .iter()
        .position(|c| matches!(c, Draw(..)))
        .unwrap();
    let cmd = frame.commands[draw].clone();
    let pipe = frame
        .commands
        .iter()
        .find_map(|c| match c {
            SetPipeline(p) => Some(*p),
            _ => None,
        })
        .unwrap();
    frame.commands.splice(
        draw..draw,
        [
            SetBindGroup(0, inactive),
            cmd.clone(),
            SetBindGroup(0, inactive),
            SetPipeline(pipe),
            cmd,
            SetBindGroup(0, active),
        ],
    );
    frame
}

fn rebind_slot() -> Frame {
    use Command::*;
    let mut frame = rebind();
    let sites: Vec<_> = frame
        .bytes
        .windows(b"@group(0)".len())
        .enumerate()
        .filter_map(|(i, bytes)| (bytes == b"@group(0)").then_some(i))
        .collect();
    assert_eq!(sites.len(), 1, "quad binding declaration");
    frame.bytes[sites[0] + b"@group(".len()] = b'1';
    for c in &mut frame.commands {
        match c {
            CreatePipelineLayout(_, groups) => groups.push(groups[0]),
            SetBindGroup(slot, _) => *slot = 1,
            _ => {}
        }
    }
    let active = Handle::new(0, 1);
    let final_bind = frame
        .commands
        .iter()
        .rposition(|c| matches!(c, SetBindGroup(..)))
        .unwrap();
    frame.commands.insert(final_bind, SetBindGroup(0, active));
    let begin = frame
        .commands
        .iter()
        .position(|c| matches!(c, BeginRenderPass(_)))
        .unwrap();
    frame.commands.insert(begin + 1, SetBindGroup(0, active));
    frame
}

fn pipeline_change() -> Frame {
    use Command::*;
    let mut frame = scene(1);
    let begin = frame
        .commands
        .iter()
        .position(|c| matches!(c, BeginRenderPass(_)))
        .unwrap();
    let CreateRenderPipeline(active, mut silent) = frame.commands[begin - 1].clone() else {
        panic!("expected the quad pipeline before the pass");
    };
    let other = Handle::new(90, 1);
    silent.targets[0].write_mask = 0;
    frame
        .commands
        .insert(begin, CreateRenderPipeline(other, silent));
    frame.commands[begin + 2] = SetPipeline(other);
    let draw = frame
        .commands
        .iter()
        .position(|c| matches!(c, Draw(..)))
        .unwrap();
    let paint = frame.commands[draw].clone();
    frame.commands.splice(
        draw..draw,
        [
            paint.clone(),
            SetPipeline(other),
            paint,
            SetPipeline(active),
        ],
    );
    frame
}

fn depth_switch() -> Frame {
    use Command::*;
    let mut frame = modes::frame(SampleCount::One, true, false);
    let id = Handle::new(2, 1);
    let (i, mut d) = frame
        .commands
        .iter()
        .enumerate()
        .find_map(|(i, c)| match c {
            CreateRenderPipeline(_, d) => Some((i, d.clone())),
            _ => None,
        })
        .unwrap();
    let depth = d.depth.as_mut().unwrap();
    depth.compare = Compare::Always;
    depth.write = false;
    frame.commands.insert(i + 1, CreateRenderPipeline(id, d));
    let i = frame
        .commands
        .iter()
        .rposition(|c| matches!(c, Draw(..)))
        .unwrap();
    frame
        .commands
        .splice(i + 1..i + 1, [SetPipeline(id), frame.commands[i].clone()]);
    frame
}

fn blend(src: BlendFactor, dst: BlendFactor, cull: Cull) -> Frame {
    let mut f = modes::frame(SampleCount::One, false, false);
    let at = std::str::from_utf8(&f.bytes)
        .unwrap()
        .find("vec4f(1,0,0,1)")
        .unwrap();
    f.bytes
        .splice(at..at + 14, b"vec4f(.5,0,0,.5)".iter().copied());
    for c in &mut f.commands {
        match c {
            Command::CreateShaderModule(_, range, _) => range.length += 2,
            Command::CreateRenderPipeline(_, d) => {
                d.vertex_entry.offset += 2;
                d.fragment_entry.as_mut().unwrap().offset += 2;
                d.cull = cull;
                let comp = BlendComponent {
                    src,
                    dst,
                    operation: BlendOp::Add,
                };
                d.targets[0].blend = Some(BlendState {
                    color: comp.clone(),
                    alpha: comp,
                });
            }
            _ => {}
        }
    }
    let i = f
        .commands
        .iter()
        .position(|c| matches!(c, Command::Draw(..)))
        .unwrap();
    f.commands.splice(
        i..i,
        [
            Command::SetViewport(Viewport {
                x: Scalar::new(1.),
                y: Scalar::new(1.),
                width: Scalar::new(6.),
                height: Scalar::new(6.),
                min_depth: Scalar::new(0.),
                max_depth: Scalar::new(1.),
            }),
            Command::SetScissor(Rect {
                x: 2,
                y: 2,
                width: 4,
                height: 4,
            }),
        ],
    );
    f
}

fn pitched(format: Format) -> Frame {
    let row = 3 * format.bytes_per_pixel();
    let pitch = row + 3;
    let bytes: Vec<_> = (0..pitch + row).map(|v| v as u8).collect();
    let h = Handle::new(0, 1);
    Frame {
        commands: vec![
            Command::CreateTexture(
                h,
                TextureDesc {
                    size: Size {
                        width: 3,
                        height: 2,
                    },
                    format,
                    usage: TextureUsage::COPY_SRC | TextureUsage::COPY_DST,
                    samples: SampleCount::One,
                    layers: 0,
                },
            ),
            Command::WriteTexture(
                h,
                Rect {
                    x: 0,
                    y: 0,
                    width: 3,
                    height: 2,
                },
                ByteRange {
                    offset: 0,
                    length: bytes.len() as u32,
                },
                pitch,
                0,
            ),
            Command::ReadTexture {
                texture: h,
                into: 0,
            },
        ],
        bytes,
    }
}
