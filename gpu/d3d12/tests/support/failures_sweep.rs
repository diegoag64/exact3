//! The failure sweep (LLP 1187 D2, completion and retirement, and D4.2): every fallible native
//! call of the submission and presentation paths, failed alone through the FFI double, in an
//! otherwise ordinary frame or host call, with zero, one and two earlier submissions in flight
//! (their completion held by the double at the fence read) and one or two surfaces attached.
//! After each: every submission has exactly one of `Committed` and `Refused` and at most one
//! fault; a fault names a failed call only on the submission that made it, and an older
//! submission in flight is given the device's loss; a frame whose list executed is never
//! refused; frame-latency credits are conserved; and teardown keeps exactly the surfaces an
//! unfinished submission still presents.
use super::*;
use crate::ffi::Call;

const TARGET: Size = Size {
    width: 8,
    height: 8,
};

/// The point at which one call fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Point {
    /// The `index`th call of `call` in the failing frame.
    Frame(Call, u32),
    Resize,
    Detach,
    Teardown(Call),
}

/// Every case: each point, with 0, 1 and 2 submissions in flight and 1 and 2 surfaces.
pub(super) fn cases(teardown: bool) -> Vec<(Point, usize, usize)> {
    let mut out = vec![];
    for surfaces in [1, 2] {
        let mut points = vec![];
        if teardown {
            points.extend([Point::Teardown(Call::Requeue), Point::Teardown(Call::Wait)]);
        } else {
            points.extend(
                [Call::Begin, Call::Close, Call::Execute, Call::Signal].map(|c| Point::Frame(c, 0)),
            );
            for i in 0..surfaces as u32 {
                points.extend([
                    Point::Frame(Call::Present, i),
                    Point::Frame(Call::Acquire, i),
                ]);
            }
            points.extend([Point::Resize, Point::Detach]);
        }
        for in_flight in 0..3 {
            for &point in &points {
                out.push((point, in_flight, surfaces));
            }
        }
    }
    out
}

/// A buffer write, and for each of the first `surfaces` targets a clear, presented to its
/// surface where `present`.
fn ordinary(surfaces: usize, present: bool) -> Frame {
    let mut commands = vec![Command::WriteBuffer {
        buffer: h(0),
        offset: 0,
        bytes: ByteRange {
            offset: 0,
            length: 16,
        },
    }];
    for i in 0..surfaces as u32 {
        commands.extend([
            Command::BeginRenderPass(PassDesc {
                colors: vec![ColorAttachment {
                    view: h(i),
                    resolve: None,
                    load: ColorLoad::Clear([Scalar::new(0.5); 4]),
                    store: Store::Store,
                }],
                depth: None,
                reads: vec![],
                pass: 0,
            }),
            Command::EndRenderPass,
        ]);
        if present {
            commands.push(Command::Present {
                target: PresentTarget::Surface {
                    surface: SurfaceId(i),
                    texture: h(i),
                },
            });
        }
    }
    Frame {
        commands,
        bytes: vec![7; 16],
    }
}

/// A device with `surfaces` surfaces and their targets, one ordinary frame presented and
/// complete. A seeded executor's device stores the layer's messages without breaking, so
/// they count as violations.
fn opened(surfaces: usize, replies: &mut Vec<Reply>, seed: Seed) -> D3d12Device {
    let mut device = match seed {
        Seed::None => native(Capabilities::default()),
        _ => observed(Capabilities::default()),
    };
    device.wait_limit = Duration::from_millis(50);
    let mut setup = vec![Command::CreateBuffer(
        h(0),
        BufferDesc {
            size: 16,
            usage: BufferUsage::COPY_DST | BufferUsage::VERTEX,
        },
    )];
    for i in 0..surfaces as u32 {
        super::present::attach_as(&mut device, SurfaceId(i), TARGET, Format::Rgba8Unorm).unwrap();
        setup.push(Command::CreateTexture(
            h(i),
            TextureDesc {
                size: TARGET,
                format: Format::Rgba8Unorm,
                usage: ATTACHMENT,
                samples: SampleCount::One,
                layers: 0,
            },
        ));
        setup.push(Command::CreateTextureView(h(i), h(i)));
    }
    replay(
        &mut device,
        SubmissionId(1),
        &Frame {
            commands: setup,
            bytes: vec![],
        },
    );
    device.submit(SubmissionId(2), &ordinary(surfaces, true));
    device.wait_idle().unwrap();
    replies.extend(device.poll());
    device
}

/// The checks every case ends with, over all replies: one of `Committed` and `Refused` and at
/// most one fault each, and a fault that names a failed call only on `failing`.
fn replies_hold(replies: &[Reply], ids: &[u64], failing: u64) -> Vec<String> {
    let mut out = vec![];
    let calls = [
        "present",
        "signal",
        "submit",
        "command list",
        "close",
        "wait",
    ];
    for &id in ids {
        let of = |f: fn(&ReplyBody) -> bool| {
            replies
                .iter()
                .filter(|r| r.submission == SubmissionId(id) && f(&r.body))
                .count()
        };
        let outcomes = of(|b| matches!(b, ReplyBody::Committed | ReplyBody::Refused(_)));
        let faults = of(|b| matches!(b, ReplyBody::Fault { .. }));
        if outcomes != 1 || faults > 1 {
            out.push(format!(
                "submission {id}: {outcomes} outcomes, {faults} faults"
            ));
        }
        for r in replies.iter().filter(|r| r.submission == SubmissionId(id)) {
            if let ReplyBody::Fault { reason, .. } = &r.body
                && id != failing
                && (calls.iter().any(|c| reason.contains(c)) || !reason.contains("lost"))
            {
                out.push(format!(
                    "submission {id} is given another's fault: {reason}"
                ));
            }
        }
    }
    out
}

/// Each attached surface's frame-latency credits, once its presents have left the screen:
/// what it owes plus what its frame-latency object gives.
fn credits(device: &D3d12Device) -> Vec<(u32, u32)> {
    device
        .surfaces
        .iter()
        .map(|(id, s)| {
            let mut n = s.owed;
            while s.chain.acquire(50) {
                n += 1;
            }
            (*id, n)
        })
        .collect()
}

/// Runs one frame, resize or detach case; returns its violations.
fn run_case(point: Point, in_flight: usize, surfaces: usize, seed: Seed) -> Vec<String> {
    let mut replies = vec![];
    let mut device = opened(surfaces, &mut replies, seed);
    device.seed = seed;
    let mut ids = vec![2];
    device.cx().hold(Some(device.serial));
    let earlier_present = matches!(point, Point::Frame(..));
    for k in 0..in_flight as u64 {
        device.submit(SubmissionId(10 + k), &ordinary(surfaces, earlier_present));
        replies.extend(device.poll());
        ids.push(10 + k);
    }
    let mut out = vec![];
    let failing = 20;
    match point {
        Point::Frame(call, index) => {
            device.cx().arm(call, index);
            device.submit(SubmissionId(failing), &ordinary(surfaces, true));
            replies.extend(device.poll());
            ids.push(failing);
        }
        Point::Resize => {
            device.cx().arm(Call::Resize, 0);
            if device
                .resize_surface(
                    SurfaceId(0),
                    Size {
                        width: 16,
                        height: 16,
                    },
                )
                .is_ok()
            {
                out.push("a failed resize succeeded".into());
            }
            let s = &device.surfaces[&0];
            if s.size != TARGET || s.chain.buffers.is_empty() {
                out.push("a failed resize changed the surface".into());
            }
        }
        Point::Detach => {
            device.cx().arm(Call::Wait, 0);
            if device.detach_surface(SurfaceId(0)).is_ok() {
                out.push("a detach whose wait failed released the surface".into());
            }
        }
        Point::Teardown(_) => unreachable!("run in its own process"),
    }
    if !device.cx().disarm() {
        out.push("the armed call was not made".into());
    }
    device.cx().hold(None);
    let lost = device.lost;
    if !lost {
        if let Err(e) = device.wait_idle() {
            out.push(format!("wait: {e}"));
        }
        replies.extend(device.poll());
        if !device.flight.is_empty() {
            out.push("a completed submission is still held".into());
        }
    }
    let executed = matches!(
        point,
        Point::Frame(Call::Present | Call::Signal | Call::Acquire, _)
    );
    let refused = replies
        .iter()
        .any(|r| r.submission == SubmissionId(failing) && matches!(r.body, ReplyBody::Refused(_)));
    if executed && refused {
        out.push("a frame whose list executed was refused".into());
    }
    if matches!(
        point,
        Point::Frame(Call::Begin | Call::Close | Call::Execute, _)
    ) && !refused
    {
        out.push("a frame whose list never executed was not refused".into());
    }
    let losses = replies
        .iter()
        .filter(|r| matches!(r.body, ReplyBody::DeviceLost { .. }))
        .count();
    if losses != usize::from(point == Point::Frame(Call::Signal, 0)) {
        out.push(format!("{losses} losses"));
    }
    out.extend(replies_hold(&replies, &ids, failing));
    if !lost {
        // The device goes on: an ordinary frame presents every surface.
        device.submit(SubmissionId(30), &ordinary(surfaces, true));
        let _ = device.wait_idle();
        let after = device.poll();
        if !after.iter().any(|r| matches!(r.body, ReplyBody::Committed))
            || after.iter().any(|r| {
                matches!(
                    r.body,
                    ReplyBody::PresentSkipped { .. }
                        | ReplyBody::Refused(_)
                        | ReplyBody::Fault { .. }
                )
            })
        {
            out.push(format!("the next frame did not present: {after:?}"));
        }
    }
    for (id, n) in credits(&device) {
        if n != 2 {
            out.push(format!("surface {id} has {n} frame-latency credits"));
        }
    }
    if lost {
        let _ = device.take_debug_messages();
        if let Err(e) = device.recover_device() {
            out.push(format!("recovery: {e}"));
        } else if !device.parked.is_empty() {
            out.push("recovery kept a finished lost device".into());
        }
    }
    let messages = device.take_debug_messages();
    if !messages.is_empty() {
        out.push(format!("layer: {}", messages.join("; ")));
    }
    out
}

/// Runs one teardown case; returns its violations. The first earlier submission presents the
/// last surface, the others none; the device drops with their completion held and the armed
/// call failing.
fn teardown_case(call: Call, in_flight: usize, surfaces: usize) -> Vec<String> {
    let mut replies = vec![];
    let mut device = opened(surfaces, &mut replies, Seed::None);
    let done = device.serial;
    device.cx().hold(Some(done));
    let last = surfaces as u32 - 1;
    for k in 0..in_flight as u64 {
        let mut f = ordinary(surfaces, false);
        if k == 0 {
            f.commands.push(Command::Present {
                target: PresentTarget::Surface {
                    surface: SurfaceId(last),
                    texture: h(last),
                },
            });
        }
        device.submit(SubmissionId(10 + k), &f);
        device.poll();
    }
    let unfinished: Vec<u32> = device
        .surfaces
        .iter()
        .filter(|(_, s)| s.last > done)
        .map(|(id, _)| *id)
        .collect();
    device.cx().arm(call, 0);
    crate::present::RELEASED.with(|r| r.borrow_mut().clear());
    let cx = device.cx.clone().unwrap();
    drop(device);
    let made = cx.disarm();
    let released = crate::present::RELEASED.with(|r| r.borrow().clone());
    let mut out = vec![];
    for id in 0..surfaces as u32 {
        let kept = !released.contains(&id);
        if kept != unfinished.contains(&id) {
            out.push(format!(
                "surface {id}: kept {kept}, unfinished {}",
                unfinished.contains(&id)
            ));
        }
    }
    if in_flight > 0 && !made {
        out.push("the armed call was not made".into());
    }
    out
}

/// 54 frame, resize and detach cases. Seeded: an executor that keeps no account of a failed
/// frame's acquisitions, and one that refuses a frame whose list executed, are each found.
#[test]
fn failure_sweep_over_frames_and_host_calls() {
    let _serial = serial();
    let all = cases(false);
    let mut failures = vec![];
    for &(point, in_flight, surfaces) in &all {
        for f in run_case(point, in_flight, surfaces, Seed::None) {
            failures.push(format!(
                "{point:?}, {in_flight} in flight, {surfaces} surfaces: {f}"
            ));
        }
    }
    eprintln!("{} cases, {} violations", all.len(), failures.len());
    for f in failures.iter().take(16) {
        eprintln!("  {f}");
    }
    assert!(failures.is_empty(), "{} violations", failures.len());
    for (seed, point) in [
        (Seed::ForgetCredits, Point::Frame(Call::Present, 0)),
        (Seed::RefuseExecuted, Point::Frame(Call::Signal, 0)),
    ] {
        let found: Vec<_> = [0, 1, 2]
            .into_iter()
            .flat_map(|in_flight| run_case(point, in_flight, 1, seed))
            .collect();
        eprintln!(
            "{seed:?}: {} violations, first {:?}",
            found.len(),
            found.first()
        );
        assert!(!found.is_empty(), "{seed:?} passed the sweep");
    }
}

/// 12 teardown cases, in a child process, which keeps what each teardown keeps; the child
/// must report having run them all.
#[test]
fn failure_sweep_over_teardown() {
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::failures_sweep::teardown_cases_leg"])
        .args(["--include-ignored", "--nocapture", "--test-threads=1"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&child.stdout).into_owned();
    eprintln!("{out}");
    let count = cases(true).len();
    assert!(
        child.status.success()
            && out.contains(&format!("teardown cases run: {count}, violations: 0")),
        "{out}"
    );
}

#[test]
#[ignore = "run by failure_sweep_over_teardown in a child process"]
fn teardown_cases_leg() {
    let _serial = serial();
    let all = cases(true);
    let mut violations = 0;
    for &(point, in_flight, surfaces) in &all {
        let Point::Teardown(call) = point else {
            unreachable!()
        };
        for f in teardown_case(call, in_flight, surfaces) {
            println!("{point:?}, {in_flight} in flight, {surfaces} surfaces: {f}");
            violations += 1;
        }
    }
    println!(
        "teardown cases run: {}, violations: {violations}",
        all.len()
    );
}
