//! Presentation through composition swap chains (LLP 1187 D4.2, §10): acquisition, the
//! present, resize, a surface not acquired or occluded, teardown that waits for the fence,
//! and a loss with a surface attached.
use super::*;

const SURFACE: SurfaceId = SurfaceId(0);

fn size(width: u32, height: u32) -> Size {
    Size { width, height }
}

/// Attaches the surface, and returns whether a swap chain double stands in for it: where no
/// flip-model swap chain can be made, as in a session without desktop composition, which
/// reports `DXGI_ERROR_NOT_CURRENTLY_AVAILABLE`, the double's back buffers are committed
/// textures that rotate at each present, and DXGI's own calls are not exercised.
/// `EXACT_D3D12_REAL_SWAPCHAIN=1` refuses the double, so a run that must exercise DXGI
/// cannot pass on it.
fn attach(device: &mut D3d12Device, extent: Size, format: Format) -> Result<bool, String> {
    attach_as(device, SURFACE, extent, format)
}

pub(super) fn attach_as(
    device: &mut D3d12Device,
    surface: SurfaceId,
    extent: Size,
    format: Format,
) -> Result<bool, String> {
    match device.attach_surface(surface, extent, format) {
        Err(e) if e.contains("0x887A0022") => {
            assert!(
                std::env::var("EXACT_D3D12_REAL_SWAPCHAIN").as_deref() != Ok("1"),
                "a DXGI swap chain is required and none can be made: {e}"
            );
            eprintln!("path: double; no flip-model swap chain here: {e}");
            crate::ffi::SWAPCHAIN_DOUBLE.with(|d| d.set(true));
            let attached = device.attach_surface(surface, extent, format);
            crate::ffi::SWAPCHAIN_DOUBLE.with(|d| d.set(false));
            attached.map(|()| true)
        }
        other => {
            eprintln!("path: DXGI");
            other.map(|()| false)
        }
    }
}

/// A target at `slot` (made when `make`), cleared to `colour` and presented to the surface.
fn frame(slot: u32, extent: Size, colour: [f32; 4], make: bool) -> Frame {
    let mut commands = vec![];
    if make {
        commands.extend([
            Command::CreateTexture(
                h(slot),
                TextureDesc {
                    size: extent,
                    format: Format::Rgba8Unorm,
                    usage: ATTACHMENT,
                    samples: SampleCount::One,
                    layers: 0,
                },
            ),
            Command::CreateTextureView(h(slot), h(slot)),
        ]);
    }
    commands.extend([
        Command::BeginRenderPass(PassDesc {
            colors: vec![ColorAttachment {
                view: h(slot),
                resolve: None,
                load: ColorLoad::Clear(colour.map(Scalar::new)),
                store: Store::Store,
            }],
            depth: None,
            reads: vec![],
            pass: 0,
        }),
        Command::EndRenderPass,
        Command::Present {
            target: PresentTarget::Surface {
                surface: SURFACE,
                texture: h(slot),
            },
        },
    ]);
    Frame {
        commands,
        bytes: vec![],
    }
}

/// Submits a frame, waits for the queue and returns every reply.
fn run(device: &mut D3d12Device, id: u64, frame: &Frame) -> Vec<Reply> {
    device.submit(SubmissionId(id), frame);
    device.wait_idle().unwrap();
    device.poll()
}

fn skipped(replies: &[Reply]) -> bool {
    replies
        .iter()
        .any(|r| matches!(r.body, ReplyBody::PresentSkipped { surface } if surface == SURFACE))
}

fn refused(replies: &[Reply]) -> Option<&str> {
    replies.iter().find_map(|r| match &r.body {
        ReplyBody::Refused(r) => Some(r.reason.as_str()),
        _ => None,
    })
}

/// Frames clear a target and present it to a 64 x 64 surface, more frames than the swap chain
/// has buffers: each is acquired, its back buffer holds the target's bytes before the present,
/// and its barriers are the tracker's, ending with the back buffer's return to the present
/// state. The surface is then resized, takes a target of its new size and refuses one of
/// the old. Seeded: a tracker that keeps the back buffer out of the present state is reported
/// by the debug layer at the present.
#[test]
fn a_surface_presents_and_resizes() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    let double = attach(&mut device, size(64, 64), Format::Rgba8Unorm).unwrap();
    assert_eq!(device.swapchain(SURFACE).is_some(), !double);
    device.capture = Some(9);
    let green = [0u8, 255, 0, 255].repeat(64 * 64);
    let mut presented = 0;
    let mut traces = vec![];
    super::barriers::calls(&device);
    for n in 0..6 {
        let replies = run(
            &mut device,
            n + 1,
            &frame(0, size(64, 64), [0., 1., 0., 1.], n == 0),
        );
        assert!(refused(&replies).is_none(), "{replies:?}");
        traces.push(super::barriers::calls(&device));
        if skipped(&replies) {
            continue;
        }
        presented += 1;
        assert_eq!(readback(&replies), green, "frame {n}");
    }
    eprintln!("presented {presented} of 6 frames");
    assert!(presented > 0, "no frame was acquired");
    // After the copy, the capture reads the back buffer with two calls of its own.
    assert_eq!(
        traces[..2],
        [
            vec![
                "before 2: t0 COMMON>RT",
                "before 4: t0 RT>CS, s0 COMMON>CD",
                "before 4 (after its work): s0 CD>CS",
                "before 4 (after its work): s0 CS>CD",
                "end: s0 CD>COMMON",
            ],
            vec![
                "before 0: t0 CS>RT",
                "before 2: t0 RT>CS, s0 COMMON>CD",
                "before 2 (after its work): s0 CD>CS",
                "before 2 (after its work): s0 CS>CD",
                "end: s0 CD>COMMON",
            ],
        ]
    );
    device.resize_surface(SURFACE, size(32, 16)).unwrap();
    let replies = run(
        &mut device,
        10,
        &frame(0, size(64, 64), [0., 1., 0., 1.], false),
    );
    assert!(
        refused(&replies).is_some_and(|r| r.contains("surface's format and size")),
        "{replies:?}"
    );
    let replies = run(
        &mut device,
        11,
        &frame(1, size(32, 16), [1., 0., 0., 1.], true),
    );
    if !skipped(&replies) {
        assert_eq!(readback(&replies), [255, 0, 0, 255].repeat(32 * 16));
    }
    device.capture = None;
    device.detach_surface(SURFACE).unwrap();
    assert!(device.swapchain(SURFACE).is_none());
    assert_clean(device, "surface");

    let mut device = observed(Capabilities::default());
    attach(&mut device, size(64, 64), Format::Rgba8Unorm).unwrap();
    device.seed = Seed::Tracker(crate::states::Rule::KeepBackBuffer);
    for n in 0..4 {
        let frame = frame(0, size(64, 64), [0., 1., 0., 1.], n == 0);
        run(&mut device, n + 1, &frame);
    }
    let messages = device.take_debug_messages();
    eprintln!("seeded back buffer: {messages:?}");
    assert!(!messages.is_empty(), "the seeded present was not reported");
}

/// The two ways a present is skipped leave different states, and the barrier calls made
/// say which. A present reported occluded comes after the list executed: the target was
/// copied into the back buffer, which returned to the present state, so the target is left in
/// the copy-source state. A surface not acquired in time takes no copy and no barrier: the
/// target keeps the render-target state its pass left. Each frame commits and is answered
/// `PresentSkipped`. The surface is left unacquired by emptying its frame-latency object with
/// nothing presented, so the frame's own wait gives up.
#[test]
fn an_unacquired_or_occluded_surface_is_skipped() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    attach(&mut device, size(8, 8), Format::Rgba8Unorm).unwrap();
    super::barriers::calls(&device);
    let state = |device: &D3d12Device| device.states.get(&0).cloned();
    let occluded = frame(0, size(8, 8), [0., 0., 1., 1.], true);
    device
        .cx()
        .present_status
        .borrow_mut()
        .push_back(crate::present::OCCLUDED);
    let replies = run(&mut device, 1, &occluded);
    assert!(
        skipped(&replies) && refused(&replies).is_none(),
        "{replies:?}"
    );
    assert_eq!(
        super::barriers::calls(&device),
        [
            "before 2: t0 COMMON>RT",
            "before 4: t0 RT>CS, s0 COMMON>CD",
            "end: s0 CD>COMMON"
        ],
        "an occluded present is answered after its copy"
    );
    assert_eq!(state(&device), Some(vec![crate::states::COPY_SOURCE]));
    let replies = run(
        &mut device,
        2,
        &frame(0, size(8, 8), [0., 0., 1., 1.], false),
    );
    assert!(
        refused(&replies).is_none() && !skipped(&replies),
        "{replies:?}"
    );
    // Every frame presented so far leaves the screen within 50 ms; then nothing refills it.
    while device.surfaces[&SURFACE.0].chain.acquire(50) {}
    super::barriers::calls(&device);
    let at = Instant::now();
    let replies = run(
        &mut device,
        3,
        &frame(0, size(8, 8), [0., 0., 1., 1.], false),
    );
    eprintln!("an unacquired frame took {:?}", at.elapsed());
    assert!(
        skipped(&replies) && refused(&replies).is_none(),
        "{replies:?}"
    );
    assert_eq!(
        super::barriers::calls(&device),
        ["before 0: t0 CS>RT"],
        "an unacquired surface took a copy or a barrier"
    );
    assert_eq!(state(&device), Some(vec![crate::states::RENDER_TARGET]));
    device.detach_surface(SURFACE).unwrap();
    assert_clean(device, "skipped");
}

/// Detaching waits for the fence value of the last submission that presented the surface.
/// That submission is left in flight and every wait for its value or a later one times out (a
/// double at the fence wait), while a wait for an earlier value reads the fence: detach is
/// then an error, and the surface stays attached and presentable; once the wait returns,
/// detach releases it. A device dropped with a surface attached releases it after its fence,
/// and the adapter opens again. Seeded: a detach that does not wait, and one that waits for
/// fence value zero, each release the swap chain while the wait for the present times out.
#[test]
fn teardown_waits_for_the_fence() {
    let _serial = serial();
    fn check(seed: Seed) -> Result<(), String> {
        let mut device = native(Capabilities::default());
        attach(&mut device, size(8, 8), Format::Rgba8Unorm)?;
        run(
            &mut device,
            1,
            &frame(0, size(8, 8), [1., 1., 1., 1.], true),
        );
        device.submit(
            SubmissionId(2),
            &frame(0, size(8, 8), [1., 1., 1., 1.], false),
        );
        let last = device.serial;
        device.cx().wait_times_out.set(Some(last));
        device.seed = seed;
        let early = device.detach_surface(SURFACE);
        device.seed = Seed::None;
        device.cx().wait_times_out.set(None);
        if early.is_ok() {
            return Err(format!(
                "detached before the fence value {last} of the last present"
            ));
        }
        device.wait_idle()?;
        let replies = run(
            &mut device,
            3,
            &frame(0, size(8, 8), [1., 1., 1., 1.], false),
        );
        if refused(&replies).is_some() {
            return Err(format!("the surface was lost: {replies:?}"));
        }
        device.detach_surface(SURFACE)?;
        attach(&mut device, size(8, 8), Format::Rgba8Unorm)?;
        run(
            &mut device,
            4,
            &frame(0, size(8, 8), [1., 1., 1., 1.], false),
        );
        drop(device);
        let device = native(Capabilities::default());
        assert_clean(device, "teardown");
        Ok(())
    }
    check(Seed::None).unwrap();
    for seed in [Seed::DetachUnwaited, Seed::DetachWaitsForZero] {
        let error = check(seed).unwrap_err();
        assert!(
            error.contains("before the fence value"),
            "{seed:?}: {error}"
        );
    }
}

/// A device removed with a surface attached replies `DeviceLost`, and attach, resize and
/// detach are refused by name while it is lost; recovery releases the surface with the
/// lost device's state, so a present names it as unattached until the host attaches it
/// again, after which it presents.
#[test]
fn a_loss_with_a_surface_attached_releases_it() {
    let _serial = serial();
    let mut device = observed(Capabilities::default());
    attach(&mut device, size(8, 8), Format::Bgra8Unorm).unwrap();
    let mut first = frame(0, size(8, 8), [1., 0., 0., 1.], true);
    if let Command::CreateTexture(_, d) = &mut first.commands[0] {
        d.format = Format::Bgra8Unorm;
    }
    run(&mut device, 1, &first);
    device.cx().remove_device();
    let replies = device.poll();
    assert!(
        replies
            .iter()
            .any(|r| matches!(r.body, ReplyBody::DeviceLost { .. })),
        "{replies:?}"
    );
    for result in [
        device.resize_surface(SURFACE, size(4, 4)),
        device.detach_surface(SURFACE),
        device.attach_surface(SurfaceId(1), size(4, 4), Format::Rgba8Unorm),
    ] {
        let error = result.unwrap_err();
        assert!(error.contains("device lost"), "{error}");
    }
    device.take_debug_messages();
    device.recover_device().unwrap();
    assert!(device.swapchain(SURFACE).is_none());
    let generation = device.generation();
    let mut again = first.clone();
    for c in &mut again.commands {
        match c {
            Command::CreateTexture(t, _) => *t = Handle::new(t.index, generation),
            Command::CreateTextureView(v, t) => {
                *v = Handle::new(v.index, generation);
                *t = Handle::new(t.index, generation);
            }
            Command::BeginRenderPass(p) => {
                p.colors[0].view = Handle::new(0, generation);
            }
            Command::Present {
                target: PresentTarget::Surface { texture, .. },
            } => *texture = Handle::new(0, generation),
            _ => {}
        }
    }
    let replies = run(&mut device, 2, &again);
    assert!(
        refused(&replies).is_some_and(|r| r.contains("not attached")),
        "{replies:?}"
    );
    attach(&mut device, size(8, 8), Format::Bgra8Unorm).unwrap();
    let replies = run(&mut device, 3, &again);
    assert!(refused(&replies).is_none(), "{replies:?}");
    assert_clean(device, "loss");
}

/// A frame whose recording fails after it acquired a surface presents nothing, so its
/// acquisition is returned: after more such failures than the swap chain's frame latency,
/// later frames are still acquired and presented. Seeded: an executor that keeps no account
/// of them finds the frame-latency object empty and skips every later present.
#[test]
fn a_failed_recording_returns_its_acquisition() {
    let _serial = serial();
    fn check(failing: Seed) -> Result<(), String> {
        let mut device = native(Capabilities::default());
        attach(&mut device, size(8, 8), Format::Rgba8Unorm)?;
        let mut setup = frame(0, size(8, 8), [0., 1., 0., 1.], true);
        setup.commands.truncate(2);
        setup.commands.push(Command::CreateBuffer(
            h(0),
            BufferDesc {
                size: 16,
                usage: BufferUsage::COPY_DST | BufferUsage::VERTEX,
            },
        ));
        run(&mut device, 1, &setup);
        let mut failing_frame = frame(0, size(8, 8), [0., 1., 0., 1.], false);
        failing_frame.commands.insert(
            0,
            Command::WriteBuffer {
                buffer: h(0),
                offset: 0,
                bytes: ByteRange {
                    offset: 0,
                    length: 4,
                },
            },
        );
        failing_frame.bytes = vec![1; 4];
        device.seed = failing;
        for n in 0..3 {
            let replies = run(&mut device, 2 + n, &failing_frame);
            if refused(&replies).is_none() {
                return Err(format!("the seeded reservation did not fail: {replies:?}"));
            }
        }
        device.seed = Seed::None;
        let mut skips = 0;
        for n in 0..6 {
            let replies = run(
                &mut device,
                10 + n,
                &frame(0, size(8, 8), [0., 1., 0., 1.], false),
            );
            skips += usize::from(skipped(&replies));
        }
        if skips != 0 {
            return Err(format!("{skips} of 6 later presents skipped"));
        }
        assert_clean(device, "failed recording");
        Ok(())
    }
    check(Seed::FailReservation).unwrap();
    let error = check(Seed::ForgetAcquisition).unwrap_err();
    eprintln!("seeded: {error}");
    assert!(error.contains("later presents skipped"), "{error}");
}

/// Readings, not laws: the pace of 120 frames presented at a sync interval of one, each
/// frame's wait in `submit` (acquisition included), and how long an acquisition takes to
/// give up once the frame-latency object is empty.
#[test]
fn presentation_readings() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    let double = attach(&mut device, size(256, 256), Format::Rgba8Unorm).unwrap();
    run(
        &mut device,
        1,
        &frame(0, size(256, 256), [0., 0., 1., 1.], true),
    );
    let steady = frame(0, size(256, 256), [0., 0., 1., 1.], false);
    let (mut skips, mut waits) = (0, vec![]);
    let start = Instant::now();
    for n in 0..120 {
        let at = Instant::now();
        device.submit(SubmissionId(2 + n), &steady);
        waits.push(at.elapsed());
        for r in device.poll() {
            match r.body {
                ReplyBody::PresentSkipped { .. } => skips += 1,
                ReplyBody::Refused(_) | ReplyBody::Fault { .. } | ReplyBody::DeviceLost { .. } => {
                    panic!("{r:?}")
                }
                _ => {}
            }
        }
    }
    let total = start.elapsed();
    device.wait_idle().unwrap();
    waits.sort();
    eprintln!(
        "READING ({}) 120 frames at sync interval 1 in {total:?}, {:.2} ms a frame; {skips} skipped; \
         submit wait median {:?}, 95th {:?}, max {:?}",
        if double { "double" } else { "DXGI" },
        total.as_secs_f64() * 1000. / 120.,
        waits[60],
        waits[114],
        waits[119],
    );
    let chain = &device.surfaces[&SURFACE.0].chain;
    let mut gave_up = None;
    for taken in 0..8 {
        let at = Instant::now();
        if !chain.acquire(crate::present::ACQUIRE_MS) {
            gave_up = Some((taken, at.elapsed()));
            break;
        }
    }
    eprintln!(
        "READING ({}) an empty frame-latency object: (acquisitions taken, time to give up) {gave_up:?} at a {} ms limit",
        if double { "double" } else { "DXGI" },
        crate::present::ACQUIRE_MS
    );
    device.detach_surface(SURFACE).unwrap();
    assert_clean(device, "readings");
}

fn faulted(replies: &[Reply]) -> bool {
    replies
        .iter()
        .any(|r| matches!(r.body, ReplyBody::Fault { .. }))
}

fn lost(replies: &[Reply]) -> bool {
    replies
        .iter()
        .any(|r| matches!(r.body, ReplyBody::DeviceLost { .. }))
}

/// A resize the swap chain refuses (a double at the resize) is an error that leaves the
/// surface its buffers and size: the next frame of the old size is acquired, presented and
/// read back equal.
#[test]
fn a_failed_resize_keeps_the_surface_presenting() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    attach(&mut device, size(64, 64), Format::Rgba8Unorm).unwrap();
    let green = [0u8, 255, 0, 255].repeat(64 * 64);
    device.capture = Some(9);
    let replies = run(
        &mut device,
        1,
        &frame(0, size(64, 64), [0., 1., 0., 1.], true),
    );
    assert_eq!(readback(&replies), green);
    device.cx().resize_fails.set(true);
    let failed = device.resize_surface(SURFACE, size(32, 32));
    device.cx().resize_fails.set(false);
    assert!(failed.is_err(), "the resize double did not fail");
    let replies = run(
        &mut device,
        2,
        &frame(0, size(64, 64), [0., 1., 0., 1.], false),
    );
    assert!(
        refused(&replies).is_none() && !skipped(&replies),
        "{replies:?}"
    );
    assert_eq!(readback(&replies), green);
    device.capture = None;
    device.detach_surface(SURFACE).unwrap();
    assert_clean(device, "failed resize");
}

/// A present that fails before queuing its flip (a double in place of the present) is a
/// fault of its frame and returns the acquisition it took: after more such failures than the
/// swap chain's frame latency, later frames are still acquired and presented.
#[test]
fn a_failed_present_returns_its_acquisition() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    attach(&mut device, size(8, 8), Format::Rgba8Unorm).unwrap();
    run(
        &mut device,
        1,
        &frame(0, size(8, 8), [0., 1., 0., 1.], true),
    );
    let failure = windows::Win32::Graphics::Dxgi::DXGI_ERROR_INVALID_CALL;
    for n in 0..3 {
        device.cx().present_status.borrow_mut().push_back(failure);
        let replies = run(
            &mut device,
            2 + n,
            &frame(0, size(8, 8), [0., 1., 0., 1.], false),
        );
        assert!(
            faulted(&replies) && refused(&replies).is_none(),
            "{replies:?}"
        );
    }
    let mut skips = 0;
    for n in 0..6 {
        let replies = run(
            &mut device,
            10 + n,
            &frame(0, size(8, 8), [0., 1., 0., 1.], false),
        );
        skips += usize::from(skipped(&replies));
    }
    assert_eq!(skips, 0, "later presents skipped after failed presents");
    assert_clean(device, "failed present");
}

/// A frame presenting two surfaces whose first present reports a removal (a double in place
/// of the present) presents no further surface and loses the device; a frame whose signal
/// fails after its present (a double at the signal) keeps the present's status, here an
/// occlusion, and is answered for it.
#[test]
fn presents_stop_at_a_removal_and_keep_their_statuses() {
    let _serial = serial();
    let two = |make: bool| {
        let mut f = frame(0, size(8, 8), [0., 1., 0., 1.], make);
        f.commands.push(Command::Present {
            target: PresentTarget::Surface {
                surface: SurfaceId(1),
                texture: h(0),
            },
        });
        f
    };
    let mut device = native(Capabilities::default());
    attach(&mut device, size(8, 8), Format::Rgba8Unorm).unwrap();
    attach_as(&mut device, SurfaceId(1), size(8, 8), Format::Rgba8Unorm).unwrap();
    run(&mut device, 1, &two(true));
    device.cx().presents.set(0);
    let removed = windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED;
    device.cx().present_status.borrow_mut().push_back(removed);
    device.submit(SubmissionId(2), &two(false));
    let replies = device.poll();
    let presents = device.cx().presents.get();
    eprintln!("after a removal at the first present: {presents} presents, {replies:?}");
    assert_eq!(presents, 1, "presented past a removal");
    assert!(lost(&replies), "{replies:?}");
    drop(device);

    let mut device = native(Capabilities::default());
    attach(&mut device, size(8, 8), Format::Rgba8Unorm).unwrap();
    run(
        &mut device,
        1,
        &frame(0, size(8, 8), [0., 1., 0., 1.], true),
    );
    device
        .cx()
        .present_status
        .borrow_mut()
        .push_back(crate::present::OCCLUDED);
    device.cx().fail_signal.set(true);
    device.submit(
        SubmissionId(2),
        &frame(0, size(8, 8), [0., 1., 0., 1.], false),
    );
    let replies = device.poll();
    device.cx().fail_signal.set(false);
    eprintln!("an occluded present, then a failed signal: {replies:?}");
    assert!(
        skipped(&replies),
        "the present's status was dropped: {replies:?}"
    );
}

/// A frame whose list executed and presented before its signal failed (a double at the
/// signal) is not refused, since a refusal commits nothing: it commits, its failure is a
/// fault of the submission, and the device is lost with the frame kept in flight.
#[test]
fn a_frame_executed_before_its_signal_failed_is_not_refused() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    attach(&mut device, size(8, 8), Format::Rgba8Unorm).unwrap();
    run(
        &mut device,
        1,
        &frame(0, size(8, 8), [0., 1., 0., 1.], true),
    );
    device.cx().fail_signal.set(true);
    device.submit(
        SubmissionId(2),
        &frame(0, size(8, 8), [0., 1., 0., 1.], false),
    );
    let replies = device.poll();
    device.cx().fail_signal.set(false);
    eprintln!("a failed signal after a present: {replies:?}");
    assert!(refused(&replies).is_none(), "{replies:?}");
    let committed = replies
        .iter()
        .any(|r| r.submission == SubmissionId(2) && matches!(r.body, ReplyBody::Committed));
    assert!(
        committed && faulted(&replies) && lost(&replies),
        "{replies:?}"
    );
    assert_eq!(device.flight.len(), 1);
}

/// Detach right after a removal, before any poll, finds the loss while it waits and is
/// refused by name, as on a device already known to be lost.
#[test]
fn detach_after_a_removal_is_refused() {
    let _serial = serial();
    let mut device = observed(Capabilities::default());
    attach(&mut device, size(8, 8), Format::Rgba8Unorm).unwrap();
    run(
        &mut device,
        1,
        &frame(0, size(8, 8), [0., 1., 0., 1.], true),
    );
    device.cx().remove_device();
    let detached = device.detach_surface(SURFACE);
    eprintln!("detach after a removal: {detached:?}");
    assert!(
        detached.as_ref().is_err_and(|e| e.contains("device lost")),
        "{detached:?}"
    );
    device.take_debug_messages();
}

/// A frame that presents one unavailable surface five times waits for it once.
#[test]
fn one_unavailable_surface_is_waited_for_once_a_frame() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    attach(&mut device, size(8, 8), Format::Rgba8Unorm).unwrap();
    run(
        &mut device,
        1,
        &frame(0, size(8, 8), [0., 1., 0., 1.], true),
    );
    while device.surfaces[&SURFACE.0].chain.acquire(50) {}
    device.surfaces[&SURFACE.0].chain.attempts.set(0);
    let mut five = frame(0, size(8, 8), [0., 1., 0., 1.], false);
    let present = five.commands.last().cloned().unwrap();
    five.commands.extend(std::iter::repeat_n(present, 4));
    let at = Instant::now();
    let replies = run(&mut device, 2, &five);
    let attempts = device.surfaces[&SURFACE.0].chain.attempts.get();
    eprintln!(
        "five presents of an unavailable surface: {attempts} waits in {:?}",
        at.elapsed()
    );
    assert!(skipped(&replies), "{replies:?}");
    assert_eq!(attempts, 1);
    device.detach_surface(SURFACE).unwrap();
    assert_clean(device, "one wait");
}

/// What a teardown leg in a child process showed: whether it reached teardown with a present
/// outstanding (its own line, printed just before the device drops, naming the present's
/// fence value above the completed one), whether the surface was kept, and the leg's output.
/// A child that runs no test, or stops before teardown, prints no such line.
fn teardown_leg(name: &str) -> (bool, bool, String) {
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--include-ignored", "--nocapture"])
        .args(["--test-threads=1"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&child.stdout).into_owned();
    let err = String::from_utf8_lossy(&child.stderr).into_owned();
    let reached = out.lines().any(|l| {
        l.split_once("teardown with a present outstanding: ")
            .and_then(|(_, rest)| rest.split_once(" above "))
            .and_then(|(last, done)| Some(last.parse::<u64>().ok()? > done.parse::<u64>().ok()?))
            .unwrap_or(false)
    });
    let kept = child.status.success()
        && out.contains("1 passed")
        && out.contains("surface released: false");
    let text = format!("status {:?}\n{out}\n{err}", child.status.code());
    (reached, kept, text)
}

/// Teardown keeps a surface while its last present's fence value is outstanding: that present
/// is submitted and its signal fails (a double at the signal), so the fence stays below the
/// presented value, and signalling again at teardown fails too. The device's state, the
/// surface with it, is kept; each leg runs in a child process, which keeps it, and must show
/// it reached teardown with the present outstanding. Seeded: a teardown that releases the
/// surfaces at once, which the layer stops at its break. A leg that runs no test shows nothing
/// and passes neither way.
#[test]
fn teardown_keeps_a_surface_until_its_present_completes() {
    let (reached, kept, out) = teardown_leg("tests::present::surface_teardown_leg");
    assert!(reached && kept, "{out}");
    let (reached, kept, out) = teardown_leg("tests::present::seeded_surface_teardown_leg");
    eprintln!("seeded leg: {out}");
    let stopped = out.starts_with("status Some(2170)") || out.contains("surface released: true");
    assert!(
        reached && !kept && stopped,
        "an early release passed: {out}"
    );
    let (reached, kept, out) = teardown_leg("tests::present::no_such_leg");
    assert!(!reached && !kept, "a leg that ran no test passed: {out}");
}

/// The device's last present outstanding: submitted with its signal failing, so the fence
/// stays below its value; signalling again at teardown fails too.
fn surface_teardown(seed: Seed) {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    attach(&mut device, size(8, 8), Format::Rgba8Unorm).unwrap();
    run(
        &mut device,
        1,
        &frame(0, size(8, 8), [0., 1., 0., 1.], true),
    );
    device.cx().fail_signal.set(true);
    device.submit(
        SubmissionId(2),
        &frame(0, size(8, 8), [0., 1., 0., 1.], false),
    );
    device.poll();
    device.seed = seed;
    crate::present::RELEASED.with(|r| r.borrow_mut().clear());
    println!(
        "teardown with a present outstanding: {} above {}",
        device.surfaces[&SURFACE.0].last,
        device.cx().completed()
    );
    drop(device);
    let released = crate::present::RELEASED.with(|r| r.borrow().contains(&SURFACE.0));
    println!("surface released: {released}");
}

#[test]
#[ignore = "run by teardown_keeps_a_surface_until_its_present_completes in a child process"]
fn surface_teardown_leg() {
    surface_teardown(Seed::None);
}

#[test]
#[ignore = "run by teardown_keeps_a_surface_until_its_present_completes in a child process"]
fn seeded_surface_teardown_leg() {
    surface_teardown(Seed::ReleaseSurfacesAtDrop);
}

/// A teardown that times out over unrelated work releases a surface whose own last present
/// completed: the surface is presented and waited for, offscreen work is submitted with its
/// completion held (a double at the fence read), and signalling again at teardown fails (a
/// double at the signal). The leg runs in a child process, which keeps what teardown keeps.
#[test]
fn a_timed_out_teardown_releases_surfaces_whose_presents_completed() {
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::present::completed_surface_teardown_leg"])
        .args(["--include-ignored", "--nocapture", "--test-threads=1"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&child.stdout).into_owned();
    eprintln!("{out}");
    assert!(child.status.success() && out.contains("1 passed"), "{out}");
    assert!(out.contains("unrelated work outstanding: true"), "{out}");
    assert!(out.contains("surface released: true"), "{out}");
}

#[test]
#[ignore = "run by a_timed_out_teardown_releases_surfaces_whose_presents_completed in a child process"]
fn completed_surface_teardown_leg() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    attach(&mut device, size(8, 8), Format::Rgba8Unorm).unwrap();
    run(
        &mut device,
        1,
        &frame(0, size(8, 8), [0., 1., 0., 1.], true),
    );
    device.cx().hold(Some(device.serial));
    let mut offscreen = frame(0, size(8, 8), [0., 0., 1., 1.], false);
    offscreen.commands.pop();
    device.submit(SubmissionId(2), &offscreen);
    device.poll();
    println!(
        "unrelated work outstanding: {}",
        device.serial > device.cx().completed()
            && device.surfaces[&SURFACE.0].last <= device.cx().completed()
    );
    device.cx().fail_signal.set(true);
    crate::present::RELEASED.with(|r| r.borrow_mut().clear());
    drop(device);
    let released = crate::present::RELEASED.with(|r| r.borrow().contains(&SURFACE.0));
    println!("surface released: {released}");
}

/// A submission in flight when a later one fails gets the device's loss as its fault, not the
/// later one's failure: with an offscreen submission held in flight (a double at the fence
/// read), the next one's present reports a removal and its signal fails (doubles at both).
#[test]
fn a_failure_faults_only_its_own_submission() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    attach(&mut device, size(8, 8), Format::Rgba8Unorm).unwrap();
    run(
        &mut device,
        1,
        &frame(0, size(8, 8), [0., 1., 0., 1.], true),
    );
    device.cx().hold(Some(device.serial));
    let mut offscreen = frame(0, size(8, 8), [0., 0., 1., 1.], false);
    offscreen.commands.pop();
    device.submit(SubmissionId(2), &offscreen);
    let removed = windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED;
    device.cx().present_status.borrow_mut().push_back(removed);
    device.cx().fail_signal.set(true);
    device.submit(
        SubmissionId(3),
        &frame(0, size(8, 8), [0., 1., 0., 1.], false),
    );
    let replies = device.poll();
    device.cx().fail_signal.set(false);
    device.cx().hold(None);
    let fault = |id| {
        replies.iter().find_map(|r| match &r.body {
            ReplyBody::Fault { reason, .. } if r.submission == SubmissionId(id) => {
                Some(reason.clone())
            }
            _ => None,
        })
    };
    eprintln!("submission 2: {:?}; submission 3: {:?}", fault(2), fault(3));
    let own = fault(3).unwrap_or_default();
    assert!(
        own.contains("present") && own.contains("signal"),
        "{replies:?}"
    );
    let older = fault(2).unwrap_or_default();
    assert!(
        older.contains("lost") && !older.contains("present") && !older.contains("signal"),
        "{replies:?}"
    );
}

/// A present that reports a removal and a signal that then fails (doubles at both) each give
/// their reason in the submission's one fault.
#[test]
fn a_removal_at_present_and_a_failed_signal_are_both_reported() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    attach(&mut device, size(8, 8), Format::Rgba8Unorm).unwrap();
    run(
        &mut device,
        1,
        &frame(0, size(8, 8), [0., 1., 0., 1.], true),
    );
    let removed = windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED;
    device.cx().present_status.borrow_mut().push_back(removed);
    device.cx().fail_signal.set(true);
    device.submit(
        SubmissionId(2),
        &frame(0, size(8, 8), [0., 1., 0., 1.], false),
    );
    let replies = device.poll();
    device.cx().fail_signal.set(false);
    let faults: Vec<_> = replies
        .iter()
        .filter_map(|r| match &r.body {
            ReplyBody::Fault { reason, .. } if r.submission == SubmissionId(2) => Some(reason),
            _ => None,
        })
        .collect();
    eprintln!("faults: {faults:?}");
    assert_eq!(faults.len(), 1, "{replies:?}");
    assert!(
        faults[0].contains("present") && faults[0].contains("signal"),
        "{faults:?}"
    );
    assert!(lost(&replies), "{replies:?}");
}

/// A failed present leaves one acquisition owed, and a resize leaves the frame-latency count as
/// it was, so exactly the swap chain's frame latency of two acquisitions remains.
#[test]
fn a_resize_keeps_the_frame_latency_count() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    let double = attach(&mut device, size(8, 8), Format::Rgba8Unorm).unwrap();
    run(
        &mut device,
        1,
        &frame(0, size(8, 8), [0., 1., 0., 1.], true),
    );
    let failure = windows::Win32::Graphics::Dxgi::DXGI_ERROR_INVALID_CALL;
    device.cx().present_status.borrow_mut().push_back(failure);
    let replies = run(
        &mut device,
        2,
        &frame(0, size(8, 8), [0., 1., 0., 1.], false),
    );
    assert!(faulted(&replies), "{replies:?}");
    device.resize_surface(SURFACE, size(16, 16)).unwrap();
    let s = &device.surfaces[&SURFACE.0];
    let mut available = s.owed;
    while s.chain.acquire(50) {
        available += 1;
    }
    eprintln!(
        "({}) acquisitions available after a failed present and a resize: {available}",
        if double { "double" } else { "DXGI" }
    );
    assert_eq!(available, 2);
    device.detach_surface(SURFACE).unwrap();
    assert_clean(device, "resize count");
}
