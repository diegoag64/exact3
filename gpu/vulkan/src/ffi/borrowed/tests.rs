use super::*;
use crate::presentation_mode::Plain;
use exact_gpu_device::*;

fn source() -> Frame {
    let h = Handle::new(0, 1);
    Frame {
        commands: vec![
            Command::CreateTexture(
                h,
                TextureDesc {
                    size: Size {
                        width: 1,
                        height: 1,
                    },
                    format: Format::Rgba8Unorm,
                    usage: TextureUsage::COPY_DST | TextureUsage::TEXTURE_BINDING,
                    samples: SampleCount::One,
                    layers: 0,
                },
            ),
            Command::WriteTexture(
                h,
                Rect {
                    x: 0,
                    y: 0,
                    width: 1,
                    height: 1,
                },
                ByteRange {
                    offset: 0,
                    length: 4,
                },
                4,
                0,
            ),
            Command::Present {
                target: PresentTarget::SharedTexture(h),
            },
        ],
        bytes: vec![255, 128, 0, 255],
    }
}

#[test]
#[ignore = "requires a Vulkan driver"]
fn presents_into_borrowed_srgb_and_retires_views() {
    check_attachment(None, 1, None);
}

#[test]
#[ignore = "requires a Vulkan driver with graphics timestamps"]
fn times_a_borrowed_draw_without_a_scene_pass() {
    check_attachment(Some(97), 1, None);
}

#[test]
#[ignore = "requires a Vulkan multiview driver with timestamps"]
fn presents_both_layers_and_retires_both_views() {
    check_attachment(Some(97), 2, None);
}

#[test]
#[ignore = "requires a Vulkan multiview driver with timestamps"]
fn direct_rendering_uses_only_the_acquired_image() {
    for layers in [1, 2] {
        check_attachment(Some(97), layers, Some(SampleCount::One));
    }
}

#[test]
#[ignore = "requires a Vulkan multiview driver with timestamps and 4x MSAA"]
fn resolves_four_samples_into_the_acquired_image() {
    for layers in [1, 2] {
        check_attachment(Some(97), layers, Some(SampleCount::Four));
    }
}

#[cfg(feature = "runtime-creation")]
#[test]
#[ignore = "requires Vulkan multiview, timestamps and VK_EXT_multisampled_render_to_single_sampled"]
fn resolves_into_a_flagged_single_sample_image() {
    let gpu = crate::ffi::provider::tests::implicit_device(Capabilities::TIMESTAMP_QUERIES);
    assert!(gpu.cx.implicit_resolve);
    check_image(gpu, Some(97), 2, Some(SampleCount::Four));
}

#[cfg(feature = "runtime-creation")]
#[test]
#[ignore = "requires a Vulkan driver"]
fn presents_on_the_runtime_selected_queue_with_fences() {
    check_image(
        crate::ffi::provider::tests::device_with_fences(),
        None,
        1,
        None,
    );
}

fn check_attachment(timing: Option<u32>, layers: u32, direct: Option<SampleCount>) {
    let requested = timing.map_or(Capabilities::default(), |_| Capabilities::TIMESTAMP_QUERIES);
    let validation = std::env::var_os("EXACT_VULKAN_VALIDATION").is_some();
    let device = if layers == 2 {
        VulkanDevice::new_multiview(requested, validation)
    } else if validation {
        VulkanDevice::with_validation(requested)
    } else {
        VulkanDevice::new(requested)
    }
    .unwrap();
    assert!(!device.cx.implicit_resolve);
    check_image(device, timing, layers, direct);
}

fn check_image(
    mut device: VulkanDevice,
    timing: Option<u32>,
    layers: u32,
    direct: Option<SampleCount>,
) {
    check_submission(&mut device, timing, layers, direct);
    let messages = device.close_with_validation_messages().unwrap();
    assert!(messages.is_empty(), "{messages:#?}");
}

fn check_submission(
    device: &mut VulkanDevice,
    timing: Option<u32>,
    layers: u32,
    direct: Option<SampleCount>,
) {
    let binding = device.binding().unwrap();
    let cx = device.cx.clone();
    assert_eq!(binding.device, cx.raw.handle());
    assert_eq!(binding.physical_device, cx.physical);
    assert_eq!(binding.queue_family_index, cx.family);
    assert_eq!(binding.queue_index, 0);
    let format = vk::Format::R8G8B8A8_SRGB;
    let size = Size {
        width: 2,
        height: 2,
    };
    let extent = vk::Extent3D {
        width: 2,
        height: 2,
        depth: 1,
    };
    let image = cx
        .image(
            &vk::ImageCreateInfo::default()
                .flags(if cx.implicit_resolve {
                    vk::ImageCreateFlags::MULTISAMPLED_RENDER_TO_SINGLE_SAMPLED_EXT
                } else {
                    vk::ImageCreateFlags::empty()
                })
                .image_type(vk::ImageType::TYPE_2D)
                .format(format)
                .extent(extent)
                .mip_levels(1)
                .array_layers(layers)
                .samples(vk::SampleCountFlags::TYPE_1)
                .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC),
        )
        .unwrap();
    if let Some(samples) = direct {
        let texture = Handle::new(0, 1);
        let view = Handle::new(1, 1);
        let mut frame = Frame {
            bytes: vec![],
            commands: vec![
                Command::CreateTexture(
                    texture,
                    TextureDesc {
                        size,
                        format: Format::Rgba8UnormSrgb,
                        usage: TextureUsage::RENDER_ATTACHMENT,
                        samples: SampleCount::One,
                        layers: 0,
                    },
                ),
                Command::CreateTextureView(view, texture),
                Command::BeginRenderPass(PassDesc {
                    pass: 97,
                    reads: vec![],
                    depth: None,
                    colors: vec![ColorAttachment {
                        view,
                        resolve: None,
                        load: ColorLoad::Clear([1., 0.5, 0., 1.].map(Scalar::new)),
                        store: Store::Store,
                    }],
                }),
                Command::EndRenderPass,
            ],
        };
        // SAFETY: Each call has exclusive use of this matching attachment.
        // The queue drains before the next acquisition or external read.
        let submit = |device: &mut VulkanDevice, frame: &Frame| unsafe {
            device.submit_direct(SubmissionId(1), frame, image.raw(), format, size, layers)
        };
        if let Command::CreateTexture(_, desc) = &mut frame.commands[0] {
            desc.size.width += 1;
        }
        assert!(
            submit(device, &frame)
                .unwrap_err()
                .contains("size or format")
        );
        if let Command::CreateTexture(_, desc) = &mut frame.commands[0] {
            desc.size = size;
        }
        if let Command::BeginRenderPass(pass) = &mut frame.commands[2] {
            pass.colors[0].load = ColorLoad::Load;
        }
        assert!(
            submit(device, &frame)
                .unwrap_err()
                .contains("one clearing pass")
        );
        if let Command::BeginRenderPass(pass) = &mut frame.commands[2] {
            pass.colors[0].load = ColorLoad::Clear([1., 0.5, 0., 1.].map(Scalar::new));
        }
        assert_eq!(device.serial, 0);
        if samples == SampleCount::Four {
            let source = Handle::new(2, 1);
            let source_view = Handle::new(3, 1);
            if let Command::BeginRenderPass(pass) = &mut frame.commands[2] {
                pass.colors[0].view = source_view;
                pass.colors[0].resolve = Some(view);
            }
            assert!(
                submit(device, &frame)
                    .unwrap_err()
                    .contains("discard the multisample")
            );
            if let Command::BeginRenderPass(pass) = &mut frame.commands[2] {
                pass.colors[0].store = Store::Discard;
            }
            frame.commands.splice(
                0..0,
                [
                    Command::CreateTexture(
                        source,
                        TextureDesc {
                            size,
                            format: Format::Rgba8UnormSrgb,
                            usage: TextureUsage::RENDER_ATTACHMENT,
                            samples,
                            layers: 0,
                        },
                    ),
                    Command::CreateTextureView(source_view, source),
                ],
            );
        }
        let shadow = samples == SampleCount::Four && layers == 2;
        if shadow {
            device.share_depth_passes().unwrap();
            let depth = Handle::new(5, 1);
            let view = Handle::new(5, 1);
            frame.commands.splice(
                2..2,
                [
                    Command::CreateTexture(
                        depth,
                        TextureDesc {
                            size,
                            format: Format::Depth32Float,
                            usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::TEXTURE_BINDING,
                            samples: SampleCount::One,
                            layers: 0,
                        },
                    ),
                    Command::CreateTextureView(view, depth),
                ],
            );
            frame.commands.splice(
                6..6,
                [
                    Command::BeginRenderPass(PassDesc {
                        pass: 96,
                        reads: vec![],
                        colors: vec![],
                        depth: Some(DepthAttachment {
                            view,
                            load: DepthLoad::Clear(Scalar::new(1.)),
                            store: Store::Store,
                        }),
                    }),
                    Command::EndRenderPass,
                ],
            );
        }
        for i in 0..4 {
            submit(device, &frame).unwrap();
            if samples == SampleCount::Four {
                if shadow {
                    let crate::Object::Texture(sun) = &device.objects[&(Kind::Texture as u32, 5)]
                    else {
                        unreachable!()
                    };
                    assert_eq!(sun.desc.layers, 0);
                    assert!(device.share_depth_passes().is_err());
                }
                // The runtime texture and view never persist.
                assert_eq!(device.objects.len(), if shadow { 4 } else { 2 });
                if i == 0 {
                    frame.commands.drain(0..if shadow { 4 } else { 2 });
                }
            } else {
                assert!(device.objects.is_empty());
            }
            assert!(device.present_drawer.is_none());
            assert_eq!(device.retired.len(), 2);
            assert!(matches!(
                device.retired.back(),
                Some((serial, crate::Object::Texture(_))) if *serial == device.serial
            ));
            device.drain_images().unwrap();
            assert!(device.retired.is_empty());
            let replies = device.poll();
            assert_eq!(
                replies
                    .iter()
                    .filter(|r| matches!(r.body, ReplyBody::PassTime { .. }))
                    .count(),
                if shadow { 2 } else { 1 }
            );
            assert!(replies.iter().any(|r| matches!(
                r.body,
                ReplyBody::PassTime {
                    pass: 97,
                    nanos: Some(_)
                }
            )));
        }
        if shadow {
            let destination = cx
                .image(
                    &vk::ImageCreateInfo::default()
                        .image_type(vk::ImageType::TYPE_2D)
                        .format(format)
                        .extent(extent)
                        .mip_levels(1)
                        .array_layers(1)
                        .samples(vk::SampleCountFlags::TYPE_1)
                        .usage(
                            vk::ImageUsageFlags::COLOR_ATTACHMENT
                                | vk::ImageUsageFlags::TRANSFER_DST
                                | vk::ImageUsageFlags::TRANSFER_SRC,
                        ),
                )
                .unwrap();
            let atlas = Handle::new(8, 1);
            let region = Rect {
                x: 0,
                y: 0,
                width: 3,
                height: 2,
            };
            frame.bytes = [0, 0, 0, 0, 255, 188, 0, 255, 255, 188, 0, 255].repeat(2);
            frame.commands.splice(
                0..0,
                [
                    Command::CreateTexture(
                        atlas,
                        TextureDesc {
                            size: Size {
                                width: 3,
                                height: 2,
                            },
                            format: Format::Rgba8UnormSrgb,
                            usage: TextureUsage::COPY_SRC | TextureUsage::COPY_DST,
                            samples: SampleCount::One,
                            layers: 0,
                        },
                    ),
                    Command::WriteTexture(
                        atlas,
                        region.clone(),
                        ByteRange {
                            offset: 0,
                            length: 24,
                        },
                        12,
                        0,
                    ),
                ],
            );
            let copy = |device: &mut VulkanDevice, x| {
                let crop = ImageCrop {
                    source: atlas,
                    region: Rect {
                        x,
                        width: 2,
                        ..region
                    },
                    destination: destination.raw(),
                };
                // SAFETY: The two disjoint allocations match the projection and mono crop.
                // Drain before reading or dropping either allocation.
                unsafe {
                    device.submit_direct_with_crops(
                        SubmissionId(5),
                        &frame,
                        (image.raw(), format, size, layers),
                        None,
                        &[crop],
                    )
                }
            };
            assert!(
                copy(device, 2)
                    .unwrap_err()
                    .contains("invalid borrowed crop")
            );
            copy(device, 1).unwrap();
            device.drain_images().unwrap();
            readback(device, &destination, extent, 1);
        }
        return readback(device, &image, extent, layers);
    }
    let mut invalid = source();
    invalid.commands.pop();
    // SAFETY: This standalone attachment is live and exclusive until drained.
    let submit = |device: &mut VulkanDevice, frame: &Frame| unsafe {
        if layers == 1 && timing.is_none() {
            return device.submit_to_image(SubmissionId(1), frame, image.raw(), format, size);
        }
        let submit = if layers == 2 {
            VulkanDevice::submit_to_stereo_image
        } else {
            VulkanDevice::submit_to_image_with_timing
        };
        submit(
            device,
            SubmissionId(1),
            frame,
            image.raw(),
            format,
            size,
            timing,
        )
    };
    assert!(
        submit(device, &invalid)
            .unwrap_err()
            .contains("exactly one")
    );
    if let Some(pass) = timing {
        let mut duplicate = source();
        duplicate.commands.insert(
            0,
            Command::BeginComputePass(ComputePassDesc {
                reads: vec![],
                writes: vec![],
                pass,
            }),
        );
        assert!(
            submit(device, &duplicate)
                .unwrap_err()
                .contains("conflicts")
        );
    } else {
        // SAFETY: Same live attachment as above, with queries disabled.
        let error = unsafe {
            device.submit_to_image_with_timing(
                SubmissionId(1),
                &source(),
                image.raw(),
                format,
                size,
                Some(3),
            )
        }
        .unwrap_err();
        assert!(error.contains("TIMESTAMP_QUERIES"));
    }
    assert_eq!(device.serial, 0);
    let mut frame = source();
    if layers == 2 {
        if let Command::CreateTexture(_, d) = &mut frame.commands[0] {
            d.usage = TextureUsage::RENDER_ATTACHMENT | TextureUsage::TEXTURE_BINDING;
        }
        let view = Handle::new(0, 1);
        frame.commands.splice(
            1..2,
            [
                Command::CreateTextureView(view, Handle::new(0, 1)),
                Command::BeginRenderPass(PassDesc {
                    pass: 0,
                    reads: vec![],
                    depth: None,
                    colors: vec![ColorAttachment {
                        view,
                        resolve: None,
                        load: ColorLoad::Clear([1., 0.5, 0., 1.].map(Scalar::new)),
                        store: Store::Store,
                    }],
                }),
                Command::EndRenderPass,
            ],
        );
    }
    submit(device, &frame).unwrap();
    assert_eq!(device.flight[0]._present_held.len(), layers as usize);
    assert_eq!(device.flight.len(), 1);
    assert!(device.flight[0]._present_held[0].destination.is_some());
    device.drain_images().unwrap();
    assert!(device.flight.is_empty());
    let ids: Vec<_> = device
        .poll()
        .into_iter()
        .filter_map(|reply| {
            if let ReplyBody::PassTime { pass, nanos } = reply.body {
                assert_eq!(reply.submission, SubmissionId(1));
                assert!(nanos.is_some());
                Some(pass)
            } else {
                None
            }
        })
        .collect();
    let expected: Vec<_> = (layers == 2)
        .then_some(0)
        .into_iter()
        .chain(timing)
        .collect();
    assert_eq!(ids, expected);

    readback(device, &image, extent, layers);
}

fn readback(
    device: &mut VulkanDevice,
    image: &super::super::Image,
    extent: vk::Extent3D,
    layers: u32,
) {
    let cx = &device.cx;
    // The backend has retired its view. The original image still belongs to us.
    let bytes = 16 * u64::from(layers);
    let output = cx
        .buffer(bytes, vk::BufferUsageFlags::TRANSFER_DST, true)
        .unwrap();
    let encoder = cx.begin::<Plain>(&device.command_pools).unwrap();
    let cmd = &encoder.commands;
    let color = vk::ImageAspectFlags::COLOR;
    cmd.barrier(
        &[],
        &[vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
            .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_READ)
            .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image.raw())
            .subresource_range(
                vk::ImageSubresourceRange::default()
                    .aspect_mask(color)
                    .layer_count(layers)
                    .level_count(1),
            )],
    );
    cmd.read_image(
        image.raw(),
        &output,
        vk::BufferImageCopy::default()
            .image_extent(extent)
            .image_subresource(
                vk::ImageSubresourceLayers::default()
                    .aspect_mask(color)
                    .layer_count(layers),
            ),
    );
    cmd.barrier(
        &[vk::BufferMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::HOST)
            .dst_access_mask(vk::AccessFlags2::HOST_READ)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .buffer(output.raw())
            .size(bytes)],
        &[],
    );
    cx.end(cmd).unwrap();
    // A crop and the stereo image are read back consecutively. Reusing
    // the crop's timeline value lets the second wait return before its copy.
    device.serial += 1;
    let serial = device.serial;
    assert!(cx.submit(cmd, serial, &Default::default()).is_ok());
    cx.wait(serial).unwrap();
    for pixel in output.read(0, bytes as _).as_chunks::<4>().0 {
        assert!(
            matches!(pixel, [255, 187..=189, 0, 255]),
            "sRGB pixel {pixel:?}"
        );
    }
}

#[test]
#[ignore = "requires a Vulkan multiview driver"]
fn stereo_clears_and_reads_both_layers() {
    let mut device = VulkanDevice::new_multiview(Capabilities::default(), false).unwrap();
    let h = Handle::new(0, 1);
    let view = Handle::new(0, 1);
    let mut frame = Frame {
        commands: vec![
            Command::CreateTexture(
                h,
                TextureDesc {
                    size: Size {
                        width: 2,
                        height: 3,
                    },
                    format: Format::Rgba8Unorm,
                    usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
                    samples: SampleCount::One,
                    layers: 0,
                },
            ),
            Command::CreateTextureView(view, h),
            Command::BeginRenderPass(PassDesc {
                pass: 0,
                reads: vec![],
                colors: vec![ColorAttachment {
                    view,
                    resolve: None,
                    load: ColorLoad::Clear([1., 0., 0., 1.].map(Scalar::new)),
                    store: Store::Store,
                }],
                depth: None,
            }),
            Command::EndRenderPass,
            Command::ReadTexture {
                texture: h,
                into: 0,
            },
        ],
        bytes: vec![],
    };
    if let Command::CreateTexture(_, d) = &mut frame.commands[0] {
        d.usage = d.usage | TextureUsage::COPY_DST;
    }
    device.submit(SubmissionId(1), &frame);
    assert!(
        device
            .poll()
            .iter()
            .any(|r| matches!(&r.body, ReplyBody::Refused(e) if e.reason.contains("multiview")))
    );
    if let Command::CreateTexture(_, d) = &mut frame.commands[0] {
        d.usage = TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC;
    }
    device.submit(SubmissionId(2), &frame);
    device.drain_images().unwrap();
    let replies = device.poll();
    assert!(replies.iter().any(|r| matches!(&r.body, ReplyBody::Readback {width: 2, height: 6, bytes, ..} if *bytes == [255,0,0,255].repeat(12))), "{replies:?}");
}

#[test]
fn density_map_covers_both_edges() {
    let size = Size {
        width: 1681,
        height: 1761,
    };
    let texel = vk::Extent2D {
        width: 32,
        height: 16,
    };
    let valid = Size {
        width: 53,
        height: 111,
    };
    assert!(covers(size, valid, texel));
    assert!(!covers(size, Size { width: 52, ..valid }, texel));
    assert!(!covers(
        size,
        Size {
            height: 110,
            ..valid
        },
        texel
    ));
}

#[test]
fn seeded_borrowed_image_mutations_fail_before_submission() {
    use ash::vk::Handle as _;
    // Synthetic handle only crosses the pure validation boundary.
    let image = vk::Image::from_raw(1);
    let format = vk::Format::R8G8B8A8_SRGB;
    let size = Size {
        width: 32,
        height: 24,
    };
    assert!(check_target(image, format, size, 2, 3).is_ok());
    assert!(check_target(image, format, size, 1, 0).is_ok());
    assert!(check_target(vk::Image::null(), format, size, 2, 3).is_err());
    assert!(check_target(image, vk::Format::R8G8B8A8_UNORM, size, 2, 3).is_err());
    assert!(check_target(image, format, size, 1, 3).is_err());
    assert!(check_target(image, format, Size { width: 0, ..size }, 2, 3).is_err());
    assert!(check_target(image, format, Size { height: 0, ..size }, 2, 3).is_err());
}

#[test]
fn borrowed_submission_requires_one_shared_presentation() {
    let mut frame = source();
    assert!(check_presentation(&frame).is_ok());
    let shared = frame.commands.pop().unwrap();
    assert!(check_presentation(&frame).is_err());
    frame.commands.push(Command::Present {
        target: PresentTarget::Surface {
            surface: SurfaceId(1),
            texture: Handle::new(0, 1),
        },
    });
    assert!(check_presentation(&frame).is_err());
    frame.commands.push(shared);
    assert!(check_presentation(&frame).is_err());
}
