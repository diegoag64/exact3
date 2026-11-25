use super::*;
#[test]
fn texture_creation_uses_dimensions_and_readback_uses_buffer_limit() {
    let device = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    let texture = Handle::new(0, 1);
    let mut frame = Frame {
        commands: vec![Command::CreateTexture(
            texture,
            TextureDesc {
                size: Size {
                    width: 16,
                    height: 16,
                },
                format: Format::Rgba16Float,
                usage: TextureUsage::COPY_SRC,
                samples: SampleCount::One,
                layers: 0,
            },
        )],
        bytes: vec![],
    };
    let limits = wgpu::Limits {
        max_texture_dimension_2d: 32,
        max_buffer_size: 1024,
        ..Default::default()
    };
    assert!(device.check_limits(&frame, &limits).is_ok());
    frame
        .commands
        .push(Command::ReadTexture { texture, into: 0 });
    assert_eq!(
        device
            .check_limits(&frame, &limits)
            .unwrap_err()
            .command_index,
        1
    );
    frame.commands.pop();
    if let Command::CreateTexture(_, d) = &mut frame.commands[0] {
        d.size.width = 33;
    }
    assert_eq!(
        device
            .check_limits(&frame, &limits)
            .unwrap_err()
            .command_index,
        0
    );
}
#[cfg(debug_assertions)]
fn steady_uploads(replace_belt: bool) -> u64 {
    let mut device = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    device.submit(
        SubmissionId(1),
        &Frame {
            commands: vec![Command::CreateBuffer(
                Handle::new(0, 1),
                BufferDesc {
                    size: 65536,
                    usage: BufferUsage::COPY_DST,
                },
            )],
            bytes: vec![],
        },
    );
    let frame = Frame {
        commands: vec![Command::WriteBuffer {
            buffer: Handle::new(0, 1),
            offset: 0,
            bytes: ByteRange {
                offset: 0,
                length: 65536,
            },
        }],
        bytes: vec![0; 65536],
    };
    let mut allocations = 0;
    for i in 0..101 {
        if replace_belt {
            device.uploads = UploadBelt::new();
        }
        let before = device.staging_allocations();
        device.submit(SubmissionId(i + 2), &frame);
        if i > 0 {
            allocations += device.staging_allocations() - before;
        }
        device
            .raw
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        assert!(
            device
                .poll()
                .iter()
                .all(|r| !matches!(r.body, ReplyBody::Fault { .. } | ReplyBody::Refused(_)))
        );
    }
    eprintln!(
        "STAGING steady_frames=100 bytes_per_frame=65536 replace_belt={replace_belt} allocations={allocations}"
    );
    allocations
}
#[cfg(debug_assertions)]
#[test]
fn steady_uploads_allocate_zero_after_first_frame() {
    assert_eq!(steady_uploads(false), 0);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_upload_replaces_belt_each_frame() {
    assert_ne!(steady_uploads(true), 0);
}
fn creation(source: &[u8]) -> Frame {
    Frame {
        commands: vec![
            Command::CreateBuffer(
                Handle::new(0, 1),
                BufferDesc {
                    size: 4,
                    usage: BufferUsage::COPY_DST,
                },
            ),
            Command::CreateShaderModule(
                Handle::new(0, 1),
                ByteRange {
                    offset: 0,
                    length: source.len() as u32,
                },
                Capabilities::default(),
            ),
        ],
        bytes: source.to_vec(),
    }
}
fn rollback_acceptance(leak: bool) -> bool {
    let mut device = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    device.leak_refused = leak;
    device.submit(SubmissionId(1), &creation(b"oops"));
    let refused = device.poll();
    let dropped = device.resources.buffers.is_empty() && device.resources.shaders.is_empty();
    device.submit(SubmissionId(2), &creation(b"//ok"));
    let repaired = device.poll();
    dropped
        && refused
            .iter()
            .any(|r| matches!(r.body, ReplyBody::Refused(_)))
        && repaired
            .iter()
            .any(|r| matches!(r.body, ReplyBody::Committed))
}
#[test]
fn backend_objects_drop_on_refusal() {
    assert!(rollback_acceptance(false));
}
#[test]
fn seeded_refusal_commits_created_objects() {
    assert!(!rollback_acceptance(true));
}
#[test]
fn frames_behind_staged_creation_wait_in_submission_order() {
    let mut device = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    device.defer_scopes = true;
    device.submit(SubmissionId(70), &creation(b"oops"));
    device.submit(SubmissionId(20), &creation(b"//ok"));
    device.submit(
        SubmissionId(99),
        &Frame {
            commands: vec![Command::WriteBuffer {
                buffer: Handle::new(0, 1),
                offset: 0,
                bytes: ByteRange {
                    offset: 0,
                    length: 4,
                },
            }],
            bytes: vec![0; 4],
        },
    );
    assert!(device.poll().is_empty());
    #[cfg(debug_assertions)]
    assert_eq!(device.uploaded_bytes(), 0);
    device.defer_scopes = false;
    let replies = device.poll();
    assert_eq!(
        replies.iter().map(|r| r.submission).collect::<Vec<_>>(),
        [SubmissionId(70), SubmissionId(20), SubmissionId(99)]
    );
    assert!(matches!(replies[0].body, ReplyBody::Refused(_)));
    assert!(matches!(replies[1].body, ReplyBody::Committed));
    assert!(matches!(replies[2].body, ReplyBody::Committed));
    #[cfg(debug_assertions)]
    assert_eq!(device.uploaded_bytes(), 4);
}
fn identity_acceptance(wrong_identity: bool) -> bool {
    let mut device = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    device.wrong_identity = wrong_identity;
    let empty = Frame {
        commands: vec![],
        bytes: vec![],
    };
    device.submit(SubmissionId(44), &empty);
    device.submit(SubmissionId(12), &empty);
    let replies = device.poll();
    replies.len() == 2
        && replies
            .iter()
            .all(|r| r.generation == 1 && matches!(r.body, ReplyBody::Committed))
        && replies.iter().map(|r| r.submission).collect::<Vec<_>>()
            == [SubmissionId(44), SubmissionId(12)]
}
#[test]
fn commit_replies_keep_submission_order_and_identity() {
    assert!(identity_acceptance(false));
}
#[test]
fn seeded_reply_loses_submission_identity() {
    assert!(!identity_acceptance(true));
}
fn generation_acceptance(reuse: bool) -> bool {
    let mut device = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    device.reuse_generation = reuse;
    device.simulate_loss();
    device.recover().unwrap();
    device.poll();
    device.submit(SubmissionId(1), &creation(b"//ok"));
    device
        .poll()
        .iter()
        .any(|r| matches!(&r.body,ReplyBody::Refused(e) if e.reason.contains("stale generation")))
}
#[test]
fn old_handles_are_refused_after_recovery() {
    assert!(generation_acceptance(false));
}
#[test]
fn seeded_device_reuses_ended_generation() {
    assert!(!generation_acceptance(true));
}
#[test]
fn seeded_creation_uses_readback_limit() {
    let mut device = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    let frame = Frame {
        commands: vec![Command::CreateTexture(
            Handle::new(0, 1),
            TextureDesc {
                size: Size {
                    width: 16,
                    height: 16,
                },
                format: Format::Rgba16Float,
                usage: TextureUsage::COPY_SRC,
                samples: SampleCount::One,
                layers: 0,
            },
        )],
        bytes: vec![],
    };
    let limits = wgpu::Limits {
        max_texture_dimension_2d: 32,
        max_buffer_size: 1024,
        ..Default::default()
    };
    assert!(device.check_limits(&frame, &limits).is_ok());
    device.limit_create_by_readback = true;
    assert!(!device.check_limits(&frame, &limits).is_ok());
}
#[test]
fn seeded_capability_gate_grants_unsupported_work() {
    for cap in [
        Capability::MultiDrawIndirect,
        Capability::TransientAttachments,
        Capability::TimestampQueries,
        Capability::IndirectFirstInstance,
        Capability::MultiDrawIndirectCount,
        Capability::ShaderF16,
        Capability::TextureCompressionAstc,
        Capability::TextureCompressionBc,
        Capability::TextureCompressionEtc2,
    ] {
        let requested = Capabilities(1 << cap as u32);
        let accepts = |r: Result<wgpu::Features, String>| matches!(r,Err(reason) if reason.contains(&format!("{cap:?}")));
        assert!(accepts(convert::features_inner(
            requested,
            wgpu::Features::empty(),
            false
        )));
        assert!(!accepts(convert::features_inner(
            requested,
            wgpu::Features::empty(),
            true
        )));
    }
}
