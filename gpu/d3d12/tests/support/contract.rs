//! The rest of D2's contract on this executor (LLP 1187 D2): uploads staged in runs of at most
//! 2 MiB, descriptor slots reused only after their fence value, and the descriptor limits of
//! resource binding tiers 1 and 2.
use super::*;
#[cfg(debug_assertions)]
use crate::encode::RUN;

/// Each chunk's size and the counters after a frame whose writes span several chunks: a
/// 3 MiB vertex buffer write whose triangle straddles the first run's end, and a 4 MiB
/// texture write read back.
#[cfg(debug_assertions)]
fn large_writes(seed: Seed) -> (Vec<u64>, Counters, usize, bool) {
    let record = triangle_record();
    let mut device = native(Capabilities::default());
    device.register_shaders(vec![record.clone()]).unwrap();
    let mut frame = triangle_frame(record.reflection.key);
    let at = (RUN - 8) as usize;
    let mut vertices = vec![0u8; 3 << 20];
    let floats: Vec<u8> = [-1f32, -1., 1., -1., -1., 1.]
        .iter()
        .flat_map(|f| f.to_le_bytes())
        .collect();
    vertices[at..at + 24].copy_from_slice(&floats);
    let pattern: Vec<u8> = (0..1024 * 1024 * 4)
        .map(|i: u32| (i * 7 % 251) as u8)
        .collect();
    let base = frame.bytes.len() as u32;
    frame.bytes.extend(&vertices);
    frame.bytes.extend(&pattern);
    let side = Size {
        width: 1024,
        height: 1024,
    };
    for c in &mut frame.commands {
        match c {
            Command::CreateBuffer(b, d) if b.index == 0 => d.size = 3 << 20,
            Command::WriteBuffer { buffer, bytes, .. } if buffer.index == 0 => {
                *bytes = ByteRange {
                    offset: base,
                    length: 3 << 20,
                }
            }
            Command::SetVertexBuffer(_, _, offset, size) => (*offset, *size) = (at as u64, 24),
            _ => {}
        }
    }
    frame.commands.extend([
        Command::CreateTexture(
            h(5),
            TextureDesc {
                size: side,
                format: Format::Rgba8Unorm,
                usage: TextureUsage::COPY_DST | TextureUsage::COPY_SRC,
                samples: SampleCount::One,
                layers: 0,
            },
        ),
        Command::WriteTexture(
            h(5),
            Rect {
                x: 0,
                y: 0,
                width: 1024,
                height: 1024,
            },
            ByteRange {
                offset: base + (3 << 20),
                length: pattern.len() as u32,
            },
            4096,
            0,
        ),
        Command::ReadTexture {
            texture: h(5),
            into: 2,
        },
    ]);
    device.seed = seed;
    let before = device.counters();
    let replies = replay(&mut device, SubmissionId(1), &frame);
    let after = device.counters();
    let images: Vec<_> = replies
        .iter()
        .filter_map(|r| match &r.body {
            ReplyBody::Readback { id, bytes, .. } => Some((*id, bytes.clone())),
            _ => None,
        })
        .collect();
    let image = |n| &images.iter().find(|(id, _)| *id == n).unwrap().1;
    let lit = image(1).chunks(4).filter(|p| p[3] == 255).count();
    let copied = *image(2) == pattern;
    device.wait_idle().unwrap();
    let sizes = device.belt.idle.iter().map(|c| c.size).collect();
    let mut counts = after;
    counts.upload_bytes -= before.upload_bytes;
    counts.upload_runs -= before.upload_runs;
    counts.upload_chunks -= before.upload_chunks;
    assert_clean(device, "large writes");
    (sizes, counts, lit, copied)
}

/// A 3 MiB buffer write and a 4 MiB texture write are staged in 2 MiB chunks, each run in
/// one: the buffer in two runs, the 16-byte uniform in one, the texture in three bands of
/// rows. Each k-byte write counts k bytes, and the bytes arrive: the straddling triangle
/// draws its 28 pixels and the texture reads back equal. Seeded: a belt that stages a buffer
/// write as one run, in a chunk its size, makes a chunk over 2 MiB.
#[cfg(debug_assertions)]
#[test]
fn uploads_run_at_most_two_mebibytes() {
    let _serial = serial();
    let (sizes, counts, lit, copied) = large_writes(Seed::None);
    assert!(sizes.iter().all(|&s| s == RUN), "chunk sizes {sizes:?}");
    assert_eq!(counts.upload_chunks, 4, "{counts:?}");
    assert_eq!(counts.upload_runs, 2 + 1 + 3, "{counts:?}");
    assert_eq!(counts.upload_bytes, (3 << 20) + 16 + (4 << 20));
    assert_eq!((lit, copied), (28, true));
    let (sizes, _, lit, copied) = large_writes(Seed::LongRuns);
    assert_eq!((lit, copied), (28, true));
    assert!(
        sizes.iter().any(|&s| s > RUN),
        "the seeded belt made no long chunk: {sizes:?}"
    );
}

fn group(index: u32) -> Frame {
    Frame {
        commands: vec![Command::CreateBindGroup(
            h(index),
            h(0),
            vec![Binding {
                binding: 0,
                resource: BindingResource::Buffer(h(1), 0, 16),
            }],
        )],
        bytes: vec![],
    }
}

fn slots(device: &D3d12Device, index: u32) -> Option<(u32, u32)> {
    match device.objects.get(&(Kind::BindGroup as u32, index)) {
        Some(Object::Group(g)) => g.views,
        _ => panic!("group {index}"),
    }
}

/// A bind group drawn by a submission whose completion is held, then destroyed: a group made
/// while completion is held takes other slots, and once completion reaches the draw's fence
/// value the next group made takes the released ones. Seeded: an executor that releases a
/// destroyed group's slots at once hands them out while its draw may still read them.
#[test]
fn released_slots_are_reused_only_after_their_fence() {
    let _serial = serial();
    fn run(early: bool) -> Result<(), String> {
        let record = triangle_record();
        let mut device = native(Capabilities::default());
        device.register_shaders(vec![record.clone()])?;
        let setup = triangle_frame(record.reflection.key);
        replay(&mut device, SubmissionId(1), &setup);
        let first = slots(&device, 0);
        let at = setup
            .commands
            .iter()
            .position(|c| matches!(c, Command::BeginRenderPass(_)))
            .unwrap();
        let draw = Frame {
            commands: setup.commands[at..].to_vec(),
            bytes: vec![],
        };
        let held = device.completed;
        device.seed = match early {
            false => Seed::HoldCompletion(held),
            true => Seed::EarlySlots(held),
        };
        device.submit(SubmissionId(2), &draw);
        let destroy = Frame {
            commands: vec![Command::Destroy(Kind::BindGroup, h(0))],
            bytes: vec![],
        };
        device.submit(SubmissionId(3), &destroy);
        device.submit(SubmissionId(4), &group(1));
        device.poll();
        if slots(&device, 1) == first {
            return Err("a slot was reused before its fence value".into());
        }
        device.seed = Seed::None;
        device.wait_idle()?;
        device.poll();
        replay(&mut device, SubmissionId(5), &group(2));
        if slots(&device, 2) != first {
            return Err("released slots were not reused after their fence value".into());
        }
        assert_clean(device, "slots");
        Ok(())
    }
    run(false).unwrap();
    let error = run(true).unwrap_err();
    assert!(error.contains("before its fence"), "{error}");
}

/// A pipeline layout at `index` of one group with `uniforms`, `textures` and `samplers`
/// bindings.
fn layout(index: u32, uniforms: u32, textures: u32, samplers: u32) -> Frame {
    let entry = |binding, kind| BindingLayout {
        binding,
        visibility: Stages::Fragment,
        kind,
    };
    let mut entries = vec![];
    let mut n = 0;
    for (count, kind) in [
        (uniforms, BindingKind::Uniform),
        (textures, BindingKind::Texture),
        (samplers, BindingKind::Sampler),
    ] {
        for _ in 0..count {
            entries.push(entry(n, kind));
            n += 1;
        }
    }
    Frame {
        commands: vec![
            Command::CreateBindGroupLayout(h(index), entries),
            Command::CreatePipelineLayout(h(index), vec![h(index)]),
        ],
        bytes: vec![],
    }
}

/// Whether a device reporting `tier` accepts each layout, in order.
fn accepted(tier: Option<i32>, seed: Seed, layouts: &[Frame]) -> Vec<bool> {
    crate::ffi::REPORTED_TIER.with(|t| t.set(tier));
    let mut device = native(Capabilities::default());
    crate::ffi::REPORTED_TIER.with(|t| t.set(None));
    device.seed = seed;
    let out = layouts
        .iter()
        .enumerate()
        .map(|(i, frame)| {
            device.submit(SubmissionId(i as u64 + 1), frame);
            let replies = device.poll();
            match &replies[..] {
                [
                    Reply {
                        body: ReplyBody::Committed,
                        ..
                    },
                ] => true,
                [
                    Reply {
                        body: ReplyBody::Refused(r),
                        ..
                    },
                ] => {
                    assert!(r.reason.contains("resource binding tier"), "{}", r.reason);
                    false
                }
                other => panic!("{other:?}"),
            }
        })
        .collect();
    assert_clean(device, "binding tier");
    out
}

/// On a device that reports tier 1, a layout over 14 uniforms, 128 textures or 16 samplers
/// is refused by name and one at each limit is made; tier 2 refuses only the uniforms, and
/// the tested device's own tier 3 refuses none. Seeded: preflight that ignores the tier lets
/// the layouts through to a device that would refuse them.
#[test]
fn binding_tier_limits_are_refused_by_name() {
    let _serial = serial();
    let layouts = [
        layout(0, 14, 128, 16),
        layout(1, 15, 0, 0),
        layout(2, 0, 129, 0),
        layout(3, 0, 0, 17),
    ];
    let tested = native(Capabilities::default()).cx().binding_tier;
    eprintln!("the tested device reports resource binding tier {tested}");
    assert_eq!(
        accepted(Some(1), Seed::None, &layouts),
        [true, false, false, false]
    );
    assert_eq!(
        accepted(Some(2), Seed::None, &layouts),
        [true, false, true, true]
    );
    if tested >= 3 {
        assert_eq!(accepted(None, Seed::None, &layouts), [true; 4]);
    }
    assert_eq!(
        accepted(Some(1), Seed::IgnoreBindingTier, &layouts),
        [true; 4],
        "the seeded preflight still refused"
    );
}

/// Groups that sample a render target hold its texture, not its views: with every one of the
/// 1,024 render target slots taken by views each sampled by a group, destroying the views
/// releases their slots once retired, though the groups live on, and another view is made.
#[test]
fn destroyed_views_release_their_target_slots_while_groups_sample_them() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    let mut commands = vec![
        Command::CreateTexture(
            h(0),
            TextureDesc {
                size: Size {
                    width: 4,
                    height: 4,
                },
                format: Format::Rgba8Unorm,
                usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::TEXTURE_BINDING,
                samples: SampleCount::One,
                layers: 0,
            },
        ),
        Command::CreateBindGroupLayout(
            h(0),
            vec![BindingLayout {
                binding: 0,
                visibility: Stages::Fragment,
                kind: BindingKind::Texture,
            }],
        ),
    ];
    for i in 0..1024 {
        commands.push(Command::CreateTextureView(h(i), h(0)));
        commands.push(Command::CreateBindGroup(
            h(i),
            h(0),
            vec![Binding {
                binding: 0,
                resource: BindingResource::Texture(h(i)),
            }],
        ));
    }
    replay(
        &mut device,
        SubmissionId(1),
        &Frame {
            commands,
            bytes: vec![],
        },
    );
    let destroy = (0..1024)
        .map(|i| Command::Destroy(Kind::TextureView, h(i)))
        .collect();
    replay(
        &mut device,
        SubmissionId(2),
        &Frame {
            commands: destroy,
            bytes: vec![],
        },
    );
    device.wait_idle().unwrap();
    device.poll();
    device.submit(
        SubmissionId(3),
        &Frame {
            commands: vec![Command::CreateTextureView(h(1024), h(0))],
            bytes: vec![],
        },
    );
    let replies = device.poll();
    assert!(
        matches!(
            &replies[..],
            [Reply {
                body: ReplyBody::Committed,
                ..
            }]
        ),
        "{replies:?}"
    );
    assert_clean(device, "view slots");
}

/// A texture destroyed while its view and a group that sampled the view in a draw live is
/// released at its destruction's fence: neither holds a reference to it, and shared
/// validation refuses every later draw with them.
#[test]
fn a_destroyed_texture_is_released_while_a_group_names_it() {
    let _serial = serial();
    let (frames, records) = baked_frames(&[super::barriers::reads_at_two_stages()]);
    let mut device = native(Capabilities::default());
    device
        .register_shaders(records.into_iter().map(|(_, r)| r).collect())
        .unwrap();
    replay(&mut device, SubmissionId(1), &frames[0]);
    let texture = match device.objects.get(&(Kind::Texture as u32, 0)) {
        Some(Object::Texture(t)) => Rc::downgrade(t),
        _ => panic!("texture 0"),
    };
    let destroy = Frame {
        commands: vec![Command::Destroy(Kind::Texture, h(0))],
        bytes: vec![],
    };
    replay(&mut device, SubmissionId(2), &destroy);
    device.wait_idle().unwrap();
    device.poll();
    assert!(device.objects.contains_key(&(Kind::BindGroup as u32, 0)));
    assert!(device.objects.contains_key(&(Kind::TextureView as u32, 0)));
    eprintln!(
        "references to the destroyed texture after its fence: {}",
        texture.strong_count()
    );
    assert!(
        texture.upgrade().is_none(),
        "the destroyed texture is still held"
    );
    assert_clean(device, "destroyed texture");
}
