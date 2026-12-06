#![cfg(all(target_vendor = "apple", any(target_os = "macos", target_env = "sim")))]
use exact_gpu_device::*;
use exact_gpu_metal::{MetalDevice, MetalFrameExecutor, MetalSurfaceConfig, Pacing, WINDOW_FORMAT};
use objc2::rc::Retained;
use objc2_quartz_core::CAMetalLayer;
use std::num::NonZeroU32;
use std::thread;
use std::time::{Duration, Instant};

const SURFACE: SurfaceId = SurfaceId(1);

fn attach_offscreen(device: &mut MetalDevice, size: [u32; 2]) {
    attach_layer(device, CAMetalLayer::new(), size);
}

fn attach_layer(device: &mut MetalDevice, layer: Retained<CAMetalLayer>, size: [u32; 2]) {
    device
        .attach_metal_layer(
            SURFACE,
            layer,
            MetalSurfaceConfig {
                width: size[0],
                height: size[1],
                format: WINDOW_FORMAT,
                allows_next_drawable_timeout: true,
            },
        )
        .expect("attach standalone CAMetalLayer");
}

#[test]
fn m3_disabled_updates_pause_link_and_wake_nothing() {
    let mut device = MetalDevice::new(Capabilities::default()).expect("metal device");
    attach_offscreen(&mut device, [64, 64]);
    let mut exec = MetalFrameExecutor::new(SURFACE)
        .with_latency(1.0)
        .expect("valid latency");
    let pacing = exec
        .attach_and_pace(&mut device, SURFACE)
        .expect("attach and pace");
    if pacing != Pacing::DisplayLink {
        return;
    }

    let wake = NoticeWake::default();
    wake.bind();
    let armed = wake.arm();
    let deadline = MetalDevice::host_time_ns().saturating_add(40_000_000);
    let outcome = exec
        .wait(&armed, Some(deadline), 100_000_000)
        .expect("wait while disabled");
    assert!(matches!(outcome, Wait::Deadline));
    let (delivered, paused) = device
        .display_link_updates(SURFACE)
        .expect("display link updates");
    assert!(paused, "disabled updates must keep the display link paused");
    assert_eq!(delivered, 0, "paused link must deliver zero updates");
}

#[test]
fn m3_silence_past_bound_returns_rest_without_stopping_link() {
    let mut device = MetalDevice::new(Capabilities::default()).expect("metal device");
    attach_offscreen(&mut device, [64, 64]);
    let mut exec = MetalFrameExecutor::new(SURFACE);
    let pacing = exec
        .attach_and_pace(&mut device, SURFACE)
        .expect("attach and pace");
    if pacing != Pacing::DisplayLink {
        return;
    }

    let wake = NoticeWake::default();
    wake.bind();
    exec.updates(true).expect("enable updates");

    // First verify live CAMetalDisplayLink delivery or silence; if a display update
    // arrives, drop its binding so the next wait observes a quiet interval shorter than
    // one refresh (~16ms) and returns Wait::Rest without stopping the display link.
    let mut saw_rest = false;
    for _ in 0..4 {
        let armed = wake.arm();
        match exec
            .wait(&armed, None, 2_000_000)
            .expect("wait on paced layer")
        {
            Wait::Rest => {
                saw_rest = true;
                break;
            }
            Wait::Update { kind, binding, .. } => {
                assert_eq!(kind, TargetKind::Display);
                drop(binding);
            }
            other => panic!("unexpected wait outcome: {other:?}"),
        }
    }
    assert!(saw_rest, "expected Wait::Rest during display silence");
    assert_eq!(
        device.metal_pacing(SURFACE),
        Some(Pacing::DisplayLink),
        "Wait::Rest must keep Pacing::DisplayLink instead of falling back to nextDrawable"
    );
    exec.updates(false).expect("disable updates after rest");
}

#[test]
fn m3_preferred_frame_latency_validation_and_delivery() {
    for bad in [0.0_f32, 0.99, 2.01, -1.0, f32::NAN, f32::INFINITY] {
        let err = MetalFrameExecutor::new(SURFACE)
            .with_latency(bad)
            .err()
            .expect("invalid latency must be refused");
        assert!(err.contains("fix:"), "{err}");
    }
    let mut device = MetalDevice::new(Capabilities::default()).expect("metal device");
    attach_offscreen(&mut device, [64, 64]);
    assert!(
        device
            .pace_metal_layer_with_latency(SURFACE, Some(60.0), 0.5)
            .is_err()
    );
    let pacing = device
        .pace_metal_layer_with_latency(SURFACE, Some(60.0), 1.0)
        .expect("1.0 latency accepted");
    if pacing == Pacing::DisplayLink {
        device
            .set_metal_frame_latency(SURFACE, 2.0)
            .expect("2.0 latency accepted");
        assert!(device.set_metal_frame_latency(SURFACE, 3.0).is_err());
    }
}

#[test]
fn m3_outstanding_binding_refuses_second_wait() {
    let mut exec = MetalFrameExecutor::new(SURFACE);
    let wake = NoticeWake::default();
    wake.bind();
    exec.updates(true).expect("enable forecast updates");
    let armed = wake.arm();
    let first = exec
        .wait(&armed, None, 200_000_000)
        .expect("first forecast update");
    let binding = match first {
        Wait::Update {
            kind,
            period,
            binding,
            ..
        } => {
            assert_eq!(kind, TargetKind::Forecast);
            assert!(period > 0);
            binding
        }
        other => panic!("expected Wait::Update, got {other:?}"),
    };
    let armed2 = wake.arm();
    let refused = exec
        .wait(&armed2, None, 200_000_000)
        .expect_err("second wait while binding is held must be refused");
    assert!(
        refused.contains("binding") && refused.contains("fix:"),
        "{refused}"
    );
    drop(binding);

    let armed3 = wake.arm();
    let after_drop = exec
        .wait(&armed3, None, 200_000_000)
        .expect("wait succeeds after binding drop");
    assert!(matches!(after_drop, Wait::Update { .. }));
}

#[test]
fn m3_wake_interrupts_wait_without_lost_signal() {
    let mut exec = MetalFrameExecutor::new(SURFACE);
    let wake = NoticeWake::default();
    wake.bind();

    // Signalled before wait returns immediately without parking.
    let armed = wake.arm();
    wake.signal();
    let outcome = exec
        .wait(&armed, None, 500_000_000)
        .expect("pre-signalled wake");
    assert!(matches!(outcome, Wait::Wake));

    // Signalled from another thread wakes a parked wait promptly.
    let armed = wake.arm();
    let sender = wake.clone();
    let t = thread::spawn(move || {
        thread::sleep(Duration::from_millis(15));
        sender.signal();
    });
    let outcome = exec
        .wait(&armed, None, 5_000_000_000)
        .expect("cross-thread wake");
    t.join().unwrap();
    assert!(matches!(outcome, Wait::Wake));
}

#[test]
fn m3_rate_and_visibility_control_surface() {
    let mut device = MetalDevice::new(Capabilities::default()).expect("metal device");
    attach_offscreen(&mut device, [64, 64]);
    let mut exec = MetalFrameExecutor::new(SURFACE);
    exec.attach_and_pace(&mut device, SURFACE)
        .expect("attach and pace");
    exec.rate(&mut device, SURFACE, NonZeroU32::new(30).unwrap())
        .expect("apply 30 Hz cap");
    exec.visible(&mut device, false).expect("hide surface");
    exec.visible(&mut device, true).expect("show surface");
}

#[cfg(debug_assertions)]
#[test]
fn m4_background_not_permitted_faults_loses_and_recovers() {
    let mut device = MetalDevice::new(Capabilities::default()).expect("metal device");
    attach_offscreen(&mut device, [64, 64]);
    let mut exec = MetalFrameExecutor::new(SURFACE);
    let gen1 = device.generation();
    assert_eq!(gen1, 1);

    let tex = Handle::new(1, gen1);
    let view = Handle::new(1, gen1);
    let frame = Frame {
        commands: vec![
            Command::CreateTexture(
                tex,
                TextureDesc {
                    size: Size {
                        width: 64,
                        height: 64,
                    },
                    samples: SampleCount::One,
                    usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
                    format: WINDOW_FORMAT,
                    layers: 0,
                },
            ),
            Command::CreateTextureView(view, tex),
            Command::BeginRenderPass(PassDesc {
                pass: 0,
                colors: vec![ColorAttachment {
                    view,
                    resolve: None,
                    load: ColorLoad::Clear([
                        Scalar::new(0.1),
                        Scalar::new(0.2),
                        Scalar::new(0.3),
                        Scalar::new(1.0),
                    ]),
                    store: Store::Store,
                }],
                depth: None,
                reads: Vec::new(),
            }),
            Command::EndRenderPass,
            Command::Present {
                target: PresentTarget::Surface {
                    surface: SURFACE,
                    texture: tex,
                },
            },
        ],
        bytes: Vec::new(),
    };

    device.submit(SubmissionId(1), &frame);
    device.fail_next_background_command_buffer();
    let replies = device.poll();

    let saw_bg_fault = replies.iter().any(|r| {
        matches!(
            &r.body,
            ReplyBody::Fault { reason, .. }
                if reason.contains("background") && reason.contains("notPermitted")
        )
    });
    assert!(
        saw_bg_fault,
        "expected background NotPermitted fault reply, got {replies:?}"
    );
    let saw_lost = replies
        .iter()
        .any(|r| matches!(r.body, ReplyBody::DeviceLost { generation } if generation == gen1));
    assert!(saw_lost, "expected DeviceLost reply, got {replies:?}");
    // The presentation has exactly one terminal answer: one still unanswered at
    // the loss flushes as skipped; the Simulator answers NotReported at once.
    let present_outcomes = replies
        .iter()
        .filter(|r| {
            r.submission == SubmissionId(1)
                && matches!(
                    r.body,
                    ReplyBody::Presentation(_) | ReplyBody::PresentSkipped { .. }
                )
        })
        .count();
    assert_eq!(
        present_outcomes, 1,
        "the presentation must be answered once across the background loss, got {replies:?}"
    );
    assert!(device.is_lost());

    // Recover cleanly to generation 2 via FrameExecutor::recover.
    let mut recovered = exec
        .recover(Some(device), gen1 + 1)
        .expect("recover MetalDevice to generation 2");
    assert_eq!(recovered.generation(), 2);
    assert!(!recovered.is_lost());

    attach_offscreen(&mut recovered, [64, 64]);
    let tex2 = Handle::new(1, 2);
    let view2 = Handle::new(1, 2);
    let frame2 = Frame {
        commands: vec![
            Command::CreateTexture(
                tex2,
                TextureDesc {
                    size: Size {
                        width: 64,
                        height: 64,
                    },
                    samples: SampleCount::One,
                    usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
                    format: WINDOW_FORMAT,
                    layers: 0,
                },
            ),
            Command::CreateTextureView(view2, tex2),
            Command::BeginRenderPass(PassDesc {
                pass: 0,
                colors: vec![ColorAttachment {
                    view: view2,
                    resolve: None,
                    load: ColorLoad::Clear([
                        Scalar::new(0.2),
                        Scalar::new(0.4),
                        Scalar::new(0.6),
                        Scalar::new(1.0),
                    ]),
                    store: Store::Store,
                }],
                depth: None,
                reads: Vec::new(),
            }),
            Command::EndRenderPass,
            Command::Present {
                target: PresentTarget::Surface {
                    surface: SURFACE,
                    texture: tex2,
                },
            },
        ],
        bytes: Vec::new(),
    };
    recovered.submit(SubmissionId(2), &frame2);
    let replies2 = recovered.poll();
    assert!(
        replies2
            .iter()
            .any(|r| r.generation == 2 && matches!(r.body, ReplyBody::Committed)),
        "expected Committed at generation 2, got {replies2:?}"
    );
    assert!(
        !replies2
            .iter()
            .any(|r| matches!(r.body, ReplyBody::Fault { .. } | ReplyBody::Refused(_))),
        "unexpected error after recovery: {replies2:?}"
    );
}

/// A frame of commands with no picture: one buffer and its upload.
fn upload(generation: u32) -> Frame {
    upload_into(1, generation)
}

/// [`upload`] into the buffer at `index`.
fn upload_into(index: u32, generation: u32) -> Frame {
    let buffer = Handle::new(index, generation);
    Frame {
        commands: vec![
            Command::CreateBuffer(
                buffer,
                BufferDesc {
                    size: 256,
                    usage: BufferUsage::COPY_DST,
                },
            ),
            Command::WriteBuffer {
                buffer,
                offset: 0,
                bytes: ByteRange {
                    offset: 0,
                    length: 256,
                },
            },
        ],
        bytes: vec![7; 256],
    }
}

type PollBy = dyn Fn(&MetalFrameExecutor, &MetalDevice) -> Option<u64>;

/// Drives the device as the mount does with no picture owed: poll once the
/// executor's poll deadline is due, else wait for that deadline. Answers the
/// replies and the number of waits, within `budget`.
fn drive(
    exec: &mut MetalFrameExecutor,
    device: &mut MetalDevice,
    poll_by: &PollBy,
    budget: Duration,
) -> (Vec<Reply>, u32) {
    let wake = NoticeWake::default();
    wake.bind();
    let end = Instant::now() + budget;
    let (mut replies, mut waits) = (Vec::new(), 0);
    while Instant::now() < end {
        let Some(due) = poll_by(exec, device) else {
            break;
        };
        let now = MetalDevice::host_time_ns();
        if due <= now {
            replies.extend(device.poll());
            let next = poll_by(exec, device);
            assert!(
                next.is_none_or(|n| n > now),
                "a poll that drained what was ready must move the deadline past it"
            );
            continue;
        }
        let waited = exec
            .wait(&wake.arm(), Some(due), 1_000_000_000)
            .expect("wait for the poll deadline");
        assert!(matches!(waited, Wait::Deadline), "{waited:?}");
        waits += 1;
    }
    (replies, waits)
}

fn committed(replies: &[Reply]) -> bool {
    replies.iter().any(|r| r.body == ReplyBody::Committed)
}

/// An upload with no picture announces nothing; the executor's poll deadline
/// stays put until the frame thread polls, so a frame thread that waits for it
/// polls once it passes and sees the upload commit, waking a handful of times.
#[test]
fn m3_a_non_presenting_upload_completes_at_its_poll_deadline() {
    let mut device = MetalDevice::new(Capabilities::default()).expect("metal device");
    let mut exec = MetalFrameExecutor::new(SURFACE);
    device.submit(SubmissionId(1), &upload(1));
    let first = exec
        .poll_by(&device)
        .expect("work in flight has a poll deadline");
    thread::sleep(Duration::from_millis(1));
    assert_eq!(
        exec.poll_by(&device),
        Some(first),
        "the deadline does not drift"
    );
    let (replies, waits) = drive(
        &mut exec,
        &mut device,
        &|e, d| e.poll_by(d),
        Duration::from_secs(2),
    );
    assert!(committed(&replies), "{replies:?}");
    assert!(waits <= 50, "{waits} waits for one upload");
    assert_eq!(exec.poll_by(&device), None, "nothing left to poll");
}

/// The seed reads the deadline as a cadence after the clock, as before: it is
/// never due, so the frame thread wakes on it forever and never polls.
#[test]
fn m3_seeded_poll_deadline_that_moves_with_the_clock_never_polls() {
    let mut device = MetalDevice::new(Capabilities::default()).expect("metal device");
    let mut exec = MetalFrameExecutor::new(SURFACE);
    device.submit(SubmissionId(1), &upload(1));
    let drifting = |_: &MetalFrameExecutor, d: &MetalDevice| {
        d.has_pending_work()
            .then(|| MetalDevice::host_time_ns() + 4_000_000)
    };
    let (replies, waits) = drive(
        &mut exec,
        &mut device,
        &drifting,
        Duration::from_millis(200),
    );
    assert!(!committed(&replies), "{replies:?}");
    assert!(waits >= 20, "{waits} waits");
}

/// What the frame thread did for submitted uploads until none was pending,
/// counted from the first submission.
struct Polled {
    polls: u64,
    waits: u64,
    committed: usize,
    elapsed_ns: u64,
    /// The most command buffers in flight after any submission.
    in_flight: usize,
}

/// Submits `uploads` uploads one after another and drives them as the mount
/// does, counting each poll and each wait from the first submission.
fn count_polls(poll_by: &PollBy, uploads: u32) -> Polled {
    let mut device = MetalDevice::new(Capabilities::default()).expect("metal device");
    let mut exec = MetalFrameExecutor::new(SURFACE);
    let wake = NoticeWake::default();
    wake.bind();
    let started = MetalDevice::host_time_ns();
    let mut p = Polled {
        polls: 0,
        waits: 0,
        committed: 0,
        elapsed_ns: 0,
        in_flight: 0,
    };
    for index in 1..=uploads {
        device.submit(SubmissionId(u64::from(index)), &upload_into(index, 1));
        p.in_flight = p.in_flight.max(device.commands_in_flight());
    }
    let end = Instant::now() + Duration::from_secs(2);
    while Instant::now() < end {
        let Some(due) = poll_by(&exec, &device) else {
            break;
        };
        if due <= MetalDevice::host_time_ns() {
            p.polls += 1;
            let replies = device.poll();
            p.committed += replies
                .iter()
                .filter(|r| r.body == ReplyBody::Committed)
                .count();
            continue;
        }
        exec.wait(&wake.arm(), Some(due), 1_000_000_000)
            .expect("wait for the poll deadline");
        p.waits += 1;
    }
    p.elapsed_ns = MetalDevice::host_time_ns() - started;
    p
}

/// The cost law of the poll deadline (W10). Workload: n uploads submitted,
/// of which the ring holds at most three in flight, pending for t from the
/// first submission. Counted work: the frame thread's polls and waits.
/// Bound: at most t / 4 ms + 2 polls whatever n is, and at most one wait a
/// poll plus one. Counted at n = 1 and n = 8; each upload commits, and the
/// most in flight is min(n, 3).
fn poll_law(poll_by: &PollBy) -> Result<(), String> {
    for n in [1, 8] {
        let p = count_polls(poll_by, n);
        let bound = p.elapsed_ns / 4_000_000 + 2;
        eprintln!(
            "n={n}: {} polls, {} waits, {} ns, bound {bound}, {} in flight at most",
            p.polls, p.waits, p.elapsed_ns, p.in_flight
        );
        if p.committed != n as usize {
            return Err(format!("n={n}: {} of {n} committed", p.committed));
        }
        let ring = (n as usize).min(3);
        if p.in_flight == 0 || p.in_flight > ring {
            return Err(format!(
                "n={n}: {} in flight at most; expected within 1..={ring}",
                p.in_flight
            ));
        }
        if p.polls > bound || p.waits > p.polls + 1 {
            return Err(format!(
                "n={n}: {} polls and {} waits over {} ns; bound {bound}",
                p.polls, p.waits, p.elapsed_ns
            ));
        }
    }
    Ok(())
}

#[test]
fn m3_polls_stay_within_the_cadence_bound_whatever_is_in_flight() {
    poll_law(&|e, d| e.poll_by(d)).unwrap();
}

/// The seed polls on every turn while work is pending; the law refuses it.
#[test]
fn m3_seeded_poll_on_every_turn_is_refused_by_the_law() {
    let spin = |_: &MetalFrameExecutor, d: &MetalDevice| d.has_pending_work().then_some(0);
    let why = poll_law(&spin).unwrap_err();
    assert!(why.contains("polls"), "{why}");
}

/// Deterministic ring saturation check: holding completion at 0 lets three
/// submissions fill the 3-buffer ring without timing races, refuses a fourth
/// while held, and commits cleanly once completion advances.
#[cfg(debug_assertions)]
#[test]
fn m3_ring_saturation_holds_three_in_flight_deterministically() {
    let mut device = MetalDevice::new(Capabilities::default()).expect("metal device");
    let mut exec = MetalFrameExecutor::new(SURFACE);
    device.hold_completion_at(Some(0));
    for index in 1..=3u32 {
        device.submit(SubmissionId(u64::from(index)), &upload_into(index, 1));
        assert_eq!(
            device.commands_in_flight(),
            index as usize,
            "submission {index} must stay in flight while completion is held"
        );
    }
    device.submit(SubmissionId(4), &upload_into(4, 1));
    let replies_while_held = device.poll();
    assert!(
        replies_while_held.iter().any(|r| matches!(
            &r.body,
            ReplyBody::Refused(refusal) if refusal.reason.contains("in-flight limit")
        )),
        "expected in-flight limit refusal while completion is held, got {replies_while_held:?}"
    );
    assert_eq!(device.commands_in_flight(), 3);

    device.hold_completion_at(None);
    let (drained, _) = drive(
        &mut exec,
        &mut device,
        &|e, d| e.poll_by(d),
        Duration::from_secs(2),
    );
    let committed = replies_while_held
        .iter()
        .chain(&drained)
        .filter(|r| r.body == ReplyBody::Committed)
        .count();
    assert_eq!(committed, 3, "all three held uploads must commit");
    assert_eq!(device.commands_in_flight(), 0);
}

/// A paced layer loses its device to a buffer refused in the background; the
/// frame thread disables updates (as the mount does at a loss) and recovers,
/// and the very same layer is attached and paced again at once.
#[cfg(debug_assertions)]
#[test]
fn m4_background_loss_recovers_onto_the_same_paced_layer() {
    let layer = CAMetalLayer::new();
    let mut device = MetalDevice::new(Capabilities::default()).expect("metal device");
    attach_layer(&mut device, layer.clone(), [64, 64]);
    let mut exec = MetalFrameExecutor::new(SURFACE);
    let pacing = exec
        .attach_and_pace(&mut device, SURFACE)
        .expect("attach and pace");
    if pacing != Pacing::DisplayLink {
        return;
    }
    device.submit(SubmissionId(1), &upload(1));
    device.fail_next_background_command_buffer();
    let replies = device.poll();
    assert!(
        replies.iter().any(|r| matches!(
            &r.body,
            ReplyBody::Fault { reason, .. } if reason.contains("notPermitted")
        )),
        "{replies:?}"
    );
    assert!(device.is_lost());
    exec.updates(false)
        .expect("a lost link is already disabled");
    let mut recovered = exec
        .recover(Some(device), 2)
        .expect("recover to generation 2");
    attach_layer(&mut recovered, layer, [64, 64]);
    assert_eq!(
        exec.attach_and_pace(&mut recovered, SURFACE),
        Ok(Pacing::DisplayLink),
        "the same layer is paced again"
    );
    exec.updates(true).expect("enable updates");
    let wake = NoticeWake::default();
    wake.bind();
    let deadline = MetalDevice::host_time_ns() + 2_000_000_000;
    match exec.wait(&wake.arm(), Some(deadline), 1_000_000_000) {
        Ok(Wait::Update { kind, binding, .. }) => {
            assert_eq!(kind, TargetKind::Display, "the new link delivers");
            drop(binding);
        }
        other => panic!("expected an update from the new link, got {other:?}"),
    }
    exec.updates(false).expect("disable updates");
    recovered.submit(SubmissionId(2), &upload(2));
    let (replies, _) = drive(
        &mut exec,
        &mut recovered,
        &|e, d| e.poll_by(d),
        Duration::from_secs(2),
    );
    assert!(
        replies
            .iter()
            .any(|r| r.generation == 2 && r.body == ReplyBody::Committed),
        "{replies:?}"
    );
}
