//! What a submitted list can reach is kept until its fence value completes or removal is
//! confirmed (LLP 1187 D2, completion and retirement), at each place a failure or a timeout
//! could release it early.
use super::*;

/// A list executed before its signal failed may still write its readback buffer: the frame
/// is committed, since a refusal commits nothing, its failure is a fault of the submission,
/// the device is taken as lost, and the readback buffer stays with the frame in flight until
/// a later signal on the queue shows the list complete.
#[test]
fn a_failed_signal_keeps_the_readback_buffer() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    device.cx().fail_signal.set(true);
    device.submit(SubmissionId(1), &clear_frame(ATTACHMENT));
    let replies = device.poll();
    for body in ["Committed", "Fault", "DeviceLost"] {
        assert!(
            replies
                .iter()
                .any(|r| format!("{:?}", r.body).starts_with(body)),
            "no {body}: {replies:?}"
        );
    }
    assert!(
        !replies
            .iter()
            .any(|r| matches!(r.body, ReplyBody::Refused(_))),
        "{replies:?}"
    );
    assert_eq!(device.flight.len(), 1);
    assert_eq!(
        device.flight[0].readbacks.len(),
        1,
        "the readback buffer was released"
    );
    let error = device.wait_idle().unwrap_err();
    assert!(error.contains("unconfirmed"), "{error}");
    device.cx().fail_signal.set(false);
    let serial = device.serial;
    device.cx().signal_queue(serial).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while !device.cx().wait(serial, 20).unwrap() {
        assert!(Instant::now() < end, "the drain did not complete");
    }
    assert_clean(device, "failed signal");
}

/// A wait that timed out leaves its registration on the event; the older value's completion
/// then signals it, and a later wait for a newer value must not take that wake as completion.
#[test]
fn a_stale_wake_is_not_completion() {
    let _serial = serial();
    let device = native(Capabilities::default());
    let cx = device.cx();
    assert!(!cx.wait(1, 0).unwrap());
    cx.signal_from_cpu(1);
    assert!(
        !cx.wait(2, 0).unwrap(),
        "a stale wake was taken as completion"
    );
    cx.signal_from_cpu(2);
    assert!(cx.wait(2, 0).unwrap());
    assert_clean(device, "stale wake");
}

/// At teardown the fence is short (the frame's signal failed) and the wait for it times out
/// (a double at the wait): the production check keeps the context (device, queue, fence and
/// descriptor heaps) with the frame in flight. The leg runs in a child process, which keeps
/// them.
#[test]
fn a_timed_out_teardown_keeps_the_context() {
    let _serial = serial();
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::lifetimes::teardown_leg",
            "--include-ignored",
        ])
        .args(["--nocapture", "--test-threads=1"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success(), "{out}");
    assert!(out.contains("context kept: true"), "{out}");
}

#[test]
#[ignore = "run by a_timed_out_teardown_keeps_the_context in a child process"]
fn teardown_leg() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    device.cx().fail_signal.set(true);
    device.submit(SubmissionId(1), &clear_frame(ATTACHMENT));
    device.poll();
    device.cx().fail_signal.set(false);
    device.cx().wait_times_out.set(Some(0));
    let context = Rc::downgrade(device.cx.as_ref().unwrap());
    drop(device);
    println!("context kept: {}", context.upgrade().is_some());
}

/// A loss never confirmed (the frame's signal failed and signalling again fails) keeps the
/// lost state reachable through recovery; once the device is removed, the next recovery
/// releases it before opening the adapter, so the adapter opens and draws.
#[test]
fn an_unconfirmed_loss_stays_reachable_until_removal() {
    let _serial = serial();
    let mut device = observed(Capabilities::default());
    device.cx().fail_signal.set(true);
    device.submit(SubmissionId(1), &clear_frame(ATTACHMENT));
    device.poll();
    assert!(device.lost);
    device.recover_device().unwrap();
    device.cx().remove_device();
    device.poll();
    assert!(device.lost);
    device.take_debug_messages();
    device.recover_device().unwrap();
    assert!(device.parked.is_empty());
    let frame = in_generation(&clear_frame(ATTACHMENT), device.generation());
    let replies = replay(&mut device, SubmissionId(2), &frame);
    assert_eq!(readback(&replies), [255, 0, 0, 255].repeat(16));
    assert_clean(device, "unconfirmed loss");
}

/// After a removal whose reopening fails, the adapter and the startup report stay readable,
/// and a later recovery opens the adapter.
#[test]
fn a_failed_reopening_leaves_the_queries_readable() {
    let _serial = serial();
    let mut device = observed(Capabilities::default());
    let (adapter, startup) = (device.adapter(), device.debug_startup().to_vec());
    device.cx().remove_device();
    device.poll();
    device.take_debug_messages();
    device.seed = Seed::FailReopen;
    assert!(device.recover_device().is_err());
    assert_eq!(
        (device.adapter(), device.debug_startup().to_vec()),
        (adapter, startup)
    );
    device.seed = Seed::None;
    device.recover_device().unwrap();
    let frame = in_generation(&clear_frame(ATTACHMENT), device.generation());
    replay(&mut device, SubmissionId(1), &frame);
    assert_clean(device, "failed reopening");
}

/// The clear frame with every handle in `generation`.
fn in_generation(frame: &Frame, generation: u32) -> Frame {
    let mut out = frame.clone();
    for c in &mut out.commands {
        match c {
            Command::CreateTexture(t, _) => *t = Handle::new(t.index, generation),
            Command::CreateTextureView(v, t) => {
                *v = Handle::new(v.index, generation);
                *t = Handle::new(t.index, generation);
            }
            Command::BeginRenderPass(p) => {
                p.colors[0].view = Handle::new(p.colors[0].view.index, generation)
            }
            Command::ReadTexture { texture, .. } => {
                *texture = Handle::new(texture.index, generation)
            }
            _ => {}
        }
    }
    out
}

/// A frame whose upload reservation fails is refused, and its list, which may be open, does
/// not return to the pool: the next frame records and completes cleanly.
#[test]
fn a_failed_reservation_leaves_later_frames_working() {
    let _serial = serial();
    let record = triangle_record();
    let mut device = native(Capabilities::default());
    device.register_shaders(vec![record.clone()]).unwrap();
    let frame = triangle_frame(record.reflection.key);
    device.seed = Seed::FailReservation;
    device.submit(SubmissionId(1), &frame);
    let replies = device.poll();
    assert!(
        matches!(
            &replies[..],
            [Reply {
                body: ReplyBody::Refused(_),
                ..
            }]
        ),
        "{replies:?}"
    );
    device.seed = Seed::None;
    let replies = replay(&mut device, SubmissionId(2), &frame);
    assert_eq!(
        readback(&replies).chunks(4).filter(|p| p[3] == 255).count(),
        28
    );
    assert_clean(device, "failed reservation");
}
