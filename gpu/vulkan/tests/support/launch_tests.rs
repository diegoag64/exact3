//! A first frame of many pipelines: their replies and pixels, a pipeline that fails among
//! others, a thread that cannot start or panics, and the saved pipeline cache.
use super::*;
use crate::ffi::Dealt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use vk::PipelineCreationFeedbackFlags as Feedback;

const PIPELINES: u32 = 12;

fn fails(error: vk::Result) -> Dealt {
    Dealt {
        fault: Some(error),
        ..Default::default()
    }
}

/// A frame of three pipelines, which compile as one batch: the first on the calling thread
/// and each other on a kept thread, or on the calling thread where none has begun it.
fn three() -> Frame {
    let (wgsl, shader) = draw_state_shader();
    rewrite(&draw_states::launch(3), &[(wgsl, shader)])
}

/// Submits a frame and takes its replies, or says how many pipelines the driver still holds
/// when the submission panics.
fn submitted(vk: &mut VulkanDevice, id: u64, frame: &Frame) -> Vec<Reply> {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        vk.submit(SubmissionId(id), frame);
        vk.poll()
    }));
    let live = vk.cx.live_pipelines();
    outcome.unwrap_or_else(|_| panic!("the submission panicked and left {live} pipelines live"))
}

/// The frame was refused at this command, for this reason, and nothing else was said of it.
fn refused(replies: &[Reply], command: u32, reason: &str) {
    assert!(
        matches!(replies, [Reply { body: ReplyBody::Refused(r), .. }]
            if r.command_index == command && r.reason.contains(reason)),
        "not refused at {command} for {reason}: {replies:?}"
    );
}

/// A device with nothing registered, so a test deals it what it will before its shaders are.
fn unregistered(saved: Option<&[u8]>) -> VulkanDevice {
    let validation = std::env::var_os("EXACT_VULKAN_VALIDATION").is_some();
    VulkanDevice::open_cached(Capabilities::default(), validation, saved).unwrap()
}

/// A device whose registered shaders hold a run of vertex entries, the draw-state shader
/// among them: it keeps its compile threads, made as the shaders were registered, unless a
/// saved cache loaded.
fn open(saved: Option<&[u8]>) -> VulkanDevice {
    let mut d = unregistered(saved);
    register_run(&mut d);
    d
}

fn launch() -> (Frame, Frame) {
    let (wgsl, shader) = draw_state_shader();
    let frame = draw_states::launch(PIPELINES);
    let baked = rewrite(&frame, &[(wgsl, shader)]);
    (frame, baked)
}

/// The commands that create pipelines, in order.
fn creations(frame: &Frame) -> Vec<(u32, Handle<RenderPipeline>)> {
    let pipelines = frame.commands.iter().enumerate().filter_map(|(i, c)| {
        let Command::CreateRenderPipeline(h, _) = c else {
            return None;
        };
        Some((i as u32, *h))
    });
    pipelines.collect()
}

/// What a launch's report holds of the driver's creation feedback, whatever the driver said.
/// A profile that asks for none reads none. One that asks, in core from Vulkan 1.3 or below it
/// through the extension the device offers, may be told of fewer pipelines than it made: a
/// driver may offer the extension and return no valid record. No pipeline is counted as
/// served from the cache that was not reported, and a launch with a pipeline unreported is no
/// warm reading and says why.
fn counted(device: &VulkanDevice) -> crate::PipelineCacheReport {
    let report = device.pipeline_cache().clone();
    assert_eq!(report.created, u64::from(PIPELINES));
    if device.profile().feedback == crate::Path::Legacy {
        assert_eq!((report.reported, report.stage_hits), (0, 0), "{report:?}");
    }
    assert!(
        report.hits <= report.reported && report.reported <= report.created,
        "{report:?}"
    );
    if report.reported < report.created {
        assert!(!report.warm(), "{report:?}");
        assert!(device.unread_warm_launch().is_some(), "{report:?}");
    }
    report
}

fn image(replies: &[Reply]) -> &[u8] {
    let found = replies.iter().find_map(|r| match &r.body {
        ReplyBody::Readback { bytes, .. } => Some(bytes),
        _ => None,
    });
    found.unwrap()
}

#[test]
fn a_first_frame_of_pipelines_answers_in_command_order_and_draws_the_reference_s_pixels() {
    let mut vk = open(None);
    let mut wgpu = oracle(Capabilities::default());
    let (wgsl, shader) = draw_state_shader();
    wgpu.register_shaders(vec![source(wgsl, &shader)]).unwrap();
    let (frame, baked) = launch();
    let actual = replay(&mut vk, SubmissionId(1), &baked);
    let expected = replay(&mut wgpu, SubmissionId(1), &frame);
    let width = draw_states::WIDTH as usize;
    assert_eq!(pixels("launch", &actual, &expected), width * 4 * 4);
    // More than one batch: every pipeline is ready, in command order, before the commit.
    let bodies: Vec<_> = actual.iter().map(|r| &r.body).collect();
    let ready: Vec<_> = creations(&baked)
        .into_iter()
        .map(|(_, h)| ReplyBody::PipelineReady(h))
        .collect();
    assert_eq!(ready.len(), PIPELINES as usize);
    assert!(ready.iter().eq(bodies[..ready.len()].iter().copied()));
    assert!(matches!(bodies[ready.len()], ReplyBody::PassTime { .. }));
    assert_eq!(bodies[ready.len() + 1], &ReplyBody::Committed);
    let report = vk.pipeline_cache();
    assert_eq!((report.loaded, &report.refusal), (false, &None));
    assert_eq!(report.created, u64::from(PIPELINES));
    // Each pipeline's column differs from the one before it, by pipeline or by write mask.
    let image = image(&actual);
    for x in 1..PIPELINES as usize {
        assert_ne!(image[x * 4..x * 4 + 4], image[x * 4 - 4..x * 4], "{x}");
    }
    assert_clean(vk, "launch");
}

/// A pipeline that fails among others that succeed is the frame's refusal, at its own
/// command; the earliest is named when two fail; the pipelines made beside it are released;
/// and the same frame then launches as if nothing had failed.
#[test]
fn a_pipeline_that_fails_among_others_refuses_the_frame_at_its_command() {
    let mut vk = open(None);
    let (_, baked) = launch();
    let commands = creations(&baked);
    let error = vk::Result::ERROR_OUT_OF_HOST_MEMORY;
    let mut asked = 0;
    // The fifth alone; the third and sixth of one batch; the tenth, in the second batch.
    for (failing, made) in [(vec![5], 7), (vec![3, 6], 6), (vec![10], 11)] {
        let before = {
            let mut trace = vk.cx.trace.borrow_mut();
            trace.pipelines = failing.iter().map(|n| (asked + n, fails(error))).collect();
            (trace.created, trace.destroyed)
        };
        vk.submit(SubmissionId(1), &baked);
        let replies = vk.poll();
        let index = commands[failing[0] as usize - 1].0;
        assert!(
            matches!(&replies[..], [Reply { body: ReplyBody::Refused(r), .. }]
            if r.command_index == index && r.reason.contains("ERROR_OUT_OF_HOST_MEMORY")),
            "{failing:?}: {replies:?}"
        );
        let trace = vk.cx.trace.borrow();
        // A batch is asked for whole: eight, or the frame's twelve.
        let batch = if failing[0] > 8 { 12 } else { 8 };
        assert_eq!(trace.pipelines_asked - asked, batch, "{failing:?}");
        asked = trace.pipelines_asked;
        // Everything the refused frame made is released, the pipelines beside the failure
        // among it.
        assert_eq!(
            trace.created - before.0,
            trace.destroyed - before.1,
            "{failing:?}"
        );
        assert!(trace.created - before.0 >= made, "{failing:?}");
        assert!(vk.objects.is_empty() && vk.serial == 0);
    }
    vk.cx.trace.borrow_mut().pipelines.clear();
    let mut fresh = open(None);
    let after = replay(&mut vk, SubmissionId(2), &baked);
    let expected = replay(&mut fresh, SubmissionId(2), &baked);
    assert_eq!(image(&after), image(&expected));
    assert_clean(vk, "failed launch");
}

/// A batch that stages its pipelines though one of them failed is refused: the frame goes on
/// to a draw whose pipeline was never made.
#[test]
#[should_panic(expected = "validated resource")]
fn seeded_unreported_pipeline_failure_is_refused() {
    let mut vk = open(None);
    vk.cx.trace.borrow_mut().seed = crate::trace::Seed::DropPipelineFailure;
    vk.cx.trace.borrow_mut().pipelines = vec![(5, fails(vk::Result::ERROR_OUT_OF_HOST_MEMORY))];
    vk.submit(SubmissionId(1), &launch().1);
}

/// The cache a launch saves begins the next device's cache, and the next launch draws the
/// same pixels. Changed bytes are refused by name and ignored: that launch draws them too.
#[test]
fn a_saved_pipeline_cache_is_loaded_and_a_changed_one_is_named_and_ignored() {
    let (_, baked) = launch();
    let mut cold = open(None);
    let first = replay(&mut cold, SubmissionId(1), &baked);
    let saved = cold.save_pipeline_cache().unwrap();
    assert_eq!(cold.save_pipeline_cache().unwrap(), saved);
    assert_clean(cold, "cold launch");

    let mut warm = open(Some(&saved));
    let report = warm.pipeline_cache().clone();
    assert_eq!((report.loaded, report.refusal), (true, None));
    let second = replay(&mut warm, SubmissionId(1), &baked);
    assert_eq!(image(&second), image(&first));
    let report = counted(&warm);
    eprintln!(
        "warm launch: {} of {} pipelines reported, {} from the cache; {} B saved",
        report.reported,
        report.created,
        report.hits,
        saved.len()
    );
    assert_clean(warm, "warm launch");

    let mut corrupted = saved.clone();
    let middle = corrupted.len() / 2;
    corrupted[middle] ^= 1;
    let mut foreign = saved.clone();
    // The driver version in the key, sealed again as another driver's writer would.
    foreign[16] ^= 1;
    let record = foreign.len() - 32;
    let digest = exact_gpu_manifest::sha256(&foreign[..record]);
    foreign[record..].copy_from_slice(&digest);
    for (bytes, name) in [
        (&corrupted, "is corrupted"),
        (&foreign, "saved on another device or driver"),
        (&saved[..saved.len() - 1].to_vec(), "is corrupted"),
        (&b"not a cache".to_vec(), "not an envelope of this version"),
    ] {
        let mut d = open(Some(bytes));
        let report = d.pipeline_cache().clone();
        assert!(!report.loaded, "{name}");
        assert!(
            report.refusal.as_ref().is_some_and(|r| r.contains(name)),
            "{report:?}"
        );
        let third = replay(&mut d, SubmissionId(1), &baked);
        assert_eq!(image(&third), image(&first), "{name}");
        assert_clean(d, name);
    }
}

/// The threads that made a device's native pipeline calls from the `from`th on, none of them
/// a warming call.
fn made_on(vk: &VulkanDevice, from: usize) -> Vec<std::thread::ThreadId> {
    let calls = vk.cx.pipeline_calls();
    let calls = calls.iter().filter(|call| !call.warm).skip(from);
    calls.map(|call| call.thread).collect()
}

/// A thread that cannot start leaves its batch to the calling thread, which makes each of its
/// pipelines in a native call of its own: the frame draws what it draws with every thread,
/// and when a pipeline beside it fails, the frame is refused at that command and the driver
/// keeps no pipeline.
#[test]
fn a_thread_that_cannot_start_leaves_its_pipeline_to_the_calling_thread() {
    let here = std::thread::current().id();
    let baked = three();
    let commands = creations(&baked);
    let mut plain = open(None);
    let expected = replay(&mut plain, SubmissionId(1), &baked);
    assert_eq!(plain.cx.trace.borrow().spawns_asked, 7);

    // The second of the device's threads, refused as its shaders are registered: the first
    // may already be warming. No other is asked for, and the first is ended.
    let mut vk = unregistered(None);
    vk.cx.trace.borrow_mut().failed_spawns = vec![2];
    register_run(&mut vk);
    assert_eq!(vk.launch.kept.tally().read(), [1, 1, 1]);
    let error = vk::Result::ERROR_OUT_OF_HOST_MEMORY;
    vk.cx.trace.borrow_mut().pipelines = vec![(1, fails(error))];
    let before = (vk.cx.trace.borrow().created, vk.cx.trace.borrow().destroyed);
    let replies = submitted(&mut vk, 1, &baked);
    refused(&replies, commands[0].0, "ERROR_OUT_OF_HOST_MEMORY");
    {
        // The frame's batch asked for no thread, and was dealt all three results.
        let trace = vk.cx.trace.borrow();
        assert_eq!((trace.spawns_asked, trace.pipelines_asked), (2, 3));
        assert_eq!(trace.created - before.0, trace.destroyed - before.1);
    }
    // The two the first failed beside were made, here.
    assert_eq!(made_on(&vk, 0), [here; 2]);
    assert_eq!(vk.cx.live_pipelines(), 0);
    assert!(vk.objects.is_empty() && vk.serial == 0);

    // The next batch asks again. The third of its threads is refused, while the two before
    // it are starting: all three pipelines compile on the calling thread, and the two
    // threads are ended having been given none.
    vk.cx.trace.borrow_mut().failed_spawns = vec![5];
    let replies = submitted(&mut vk, 2, &baked);
    assert!(
        replies.iter().any(|r| r.body == ReplyBody::Committed),
        "{replies:?}"
    );
    assert_eq!(
        (vk.cx.trace.borrow().spawns_asked, vk.cx.live_pipelines()),
        (5, 3)
    );
    assert_eq!(made_on(&vk, 2), [here; 3]);
    let tally = vk.launch.kept.tally();
    let given = tally.given.load(std::sync::atomic::Ordering::Acquire);
    assert_eq!((tally.read(), given), ([3, 3, 3], 0));
    let mut replies = replies;
    let deadline = Instant::now() + Duration::from_secs(30);
    while !replies
        .iter()
        .any(|r| matches!(r.body, ReplyBody::Readback { .. }))
    {
        assert!(Instant::now() < deadline);
        replies.extend(vk.poll());
    }
    assert_eq!(image(&replies), image(&expected));
    assert_clean(vk, "refused threads");
    assert_clean(plain, "three pipelines");
}

/// A compilation that panics, on a kept thread or on the calling thread, is the frame's
/// refusal at its command, by name. The pipelines made beside it are released, and the same
/// device then launches the frame.
#[test]
fn a_compilation_that_panics_refuses_the_frame_at_its_command_and_keeps_nothing() {
    let baked = three();
    let commands = creations(&baked);
    let mut vk = open(None);
    let mut asked = 0;
    // The first compiles on the calling thread; the second and third on a kept thread, or
    // on the calling thread where none has begun them.
    for panicking in [2, 3, 1] {
        let before = {
            let mut trace = vk.cx.trace.borrow_mut();
            let panics = Dealt {
                panics: true,
                ..Default::default()
            };
            trace.pipelines = vec![(asked + panicking, panics)];
            (trace.created, trace.destroyed)
        };
        let replies = submitted(&mut vk, 1, &baked);
        let command = commands[panicking as usize - 1].0;
        refused(&replies, command, "Vulkan pipeline compilation panicked");
        let trace = vk.cx.trace.borrow();
        assert_eq!(trace.pipelines_asked - asked, 3, "{panicking}");
        asked = trace.pipelines_asked;
        // The two others were made, owned and released with the refused frame.
        assert_eq!(trace.created - before.0, trace.destroyed - before.1);
        assert!(trace.created - before.0 >= 2, "{panicking}");
        assert_eq!(vk.cx.live_pipelines(), 0, "{panicking}");
        assert!(vk.objects.is_empty() && vk.serial == 0 && !vk.is_lost());
    }
    vk.cx.trace.borrow_mut().pipelines.clear();
    let mut fresh = open(None);
    let after = replay(&mut vk, SubmissionId(2), &baked);
    let expected = replay(&mut fresh, SubmissionId(2), &baked);
    assert_eq!(image(&after), image(&expected));
    assert_eq!(vk.cx.live_pipelines(), 3);
    assert_clean(vk, "panicked compilation");
}

/// A pipeline that loses the device behind an earlier pipeline's failure: the earliest
/// failure is still the frame's refusal, and the generation is lost all the same, so no
/// later frame commits on it.
#[test]
fn a_lost_device_behind_an_earlier_failure_still_ends_the_generation() {
    let (_, baked) = launch();
    let commands = creations(&baked);
    let mut vk = open(None);
    vk.cx.trace.borrow_mut().pipelines = vec![
        (1, fails(vk::Result::ERROR_OUT_OF_HOST_MEMORY)),
        (2, fails(vk::Result::ERROR_DEVICE_LOST)),
    ];
    vk.submit(SubmissionId(1), &baked);
    let replies = vk.poll();
    let frame: Vec<_> = replies
        .iter()
        .filter(|r| r.submission == SubmissionId(1))
        .cloned()
        .collect();
    refused(&frame, commands[0].0, "ERROR_OUT_OF_HOST_MEMORY");
    let lost = ReplyBody::DeviceLost { generation: 1 };
    assert!(replies.iter().any(|r| r.body == lost), "{replies:?}");
    assert!(vk.is_lost() && vk.cx.native_loss.get());
    assert_eq!(vk.cx.live_pipelines(), 0);

    let empty = Frame {
        commands: vec![],
        bytes: vec![],
    };
    vk.submit(SubmissionId(2), &empty);
    refused(&vk.poll(), 0, "fix: recover and rebuild");

    // The same frame commits only on the generation that recovery opens.
    vk.recover_device().unwrap();
    vk.submit(SubmissionId(3), &empty);
    let replies = vk.poll();
    assert!(
        matches!(
            &replies[..],
            [Reply {
                generation: 2,
                body: ReplyBody::Committed,
                ..
            }]
        ),
        "{replies:?}"
    );
    assert_clean(vk, "lost behind a failure");
}

/// Everything a frame answers when one pipeline of a batch fails and another loses the device,
/// in each order the two compilations can return in. A loss met behind the failing command
/// follows that command's refusal; a loss the failing command itself met is handled before
/// its refusal, as every other command's is. Either way the loss is taken once.
#[test]
fn a_loss_beside_a_failure_is_answered_whole_and_once_in_each_finishing_order() {
    use crate::ffi::Turn::{First, Second};
    let (_, baked) = launch();
    let command = creations(&baked)[0].0;
    let memory = vk::Result::ERROR_OUT_OF_HOST_MEMORY;
    let loss = vk::Result::ERROR_DEVICE_LOST;
    let lost = ReplyBody::DeviceLost { generation: 1 };
    for (results, turns) in [
        ([memory, loss], [First, Second]),
        ([memory, loss], [Second, First]),
        ([loss, memory], [First, Second]),
        ([loss, memory], [Second, First]),
        ([loss, loss], [First, Second]),
        ([loss, loss], [Second, First]),
    ] {
        let mut vk = open(None);
        let dealt = |n: usize| Dealt {
            fault: Some(results[n]),
            turn: turns[n],
            ..Default::default()
        };
        vk.cx.trace.borrow_mut().pipelines = vec![(1, dealt(0)), (2, dealt(1))];
        let replies: Vec<_> = submitted(&mut vk, 1, &baked)
            .into_iter()
            .map(|r| (r.submission.0, r.body))
            .collect();
        let named = |r: &Refusal| {
            r.command_index == command && r.reason.contains(&format!("{:?}", results[0]))
        };
        let whole = match &replies[..] {
            [(1, ReplyBody::Refused(r)), (0, body)] => {
                results[0] == memory && named(r) && *body == lost
            }
            [(0, body), (1, ReplyBody::Refused(r))] => {
                results[0] == loss && named(r) && *body == lost
            }
            _ => false,
        };
        assert!(whole, "{results:?} {turns:?}: {replies:?}");
        assert_eq!(
            vk.cx.trace.borrow().losses_observed,
            1,
            "{results:?} {turns:?}"
        );
        assert!(vk.is_lost() && vk.cx.native_loss.get());
        assert_eq!(vk.cx.live_pipelines(), 0);
        assert_clean(vk, "a loss beside a failure");
    }
}

/// An older frame is in flight when a pipeline of the next frame loses the device, and the
/// read of the older frame's completion that the loss path makes is lost as well. The
/// generation is lost once: one loss is observed, the older frame is faulted, the loss is
/// reported and the new frame is refused, and nothing else is said.
#[test]
fn a_loss_met_again_reading_an_older_frame_s_completion_is_observed_once() {
    let mut vk = open(None);
    let first = three();
    // The older frame is committed and stays in flight: its completion is not reaped.
    vk.cx.trace.borrow_mut().hold = true;
    let before = submitted(&mut vk, 1, &first);
    assert!(before.iter().any(|r| r.body == ReplyBody::Committed));
    assert_eq!(vk.flight.len(), 1);
    let like = first.commands.iter().find_map(|c| match c {
        Command::CreateRenderPipeline(_, d) => Some(d.clone()),
        _ => None,
    });
    let second = Frame {
        commands: vec![Command::CreateRenderPipeline(
            Handle::new(8, 1),
            like.unwrap(),
        )],
        bytes: first.bytes.clone(),
    };
    let loss = vk::Result::ERROR_DEVICE_LOST;
    {
        let mut trace = vk.cx.trace.borrow_mut();
        trace.hold = false;
        trace.pipelines = vec![(4, fails(loss))];
        trace.faults = vec![(crate::ffi::Point::Completed, loss, 1)];
    }
    let replies: Vec<_> = submitted(&mut vk, 2, &second)
        .into_iter()
        .map(|r| (r.submission.0, r.body))
        .collect();
    let whole = match &replies[..] {
        [
            (
                1,
                ReplyBody::Fault {
                    command_index: None,
                    reason,
                },
            ),
            (0, ReplyBody::DeviceLost { generation: 1 }),
            (2, ReplyBody::Refused(r)),
        ] => {
            let named = "Vulkan device lost (ERROR_DEVICE_LOST)";
            reason.contains(named) && r.command_index == 0 && r.reason.contains(named)
        }
        _ => false,
    };
    assert!(whole, "{replies:?}");
    // Both results were dealt: the pipeline's, and the completion read's.
    assert!(vk.cx.trace.borrow().faults.is_empty());
    assert_eq!(vk.cx.trace.borrow().losses_observed, 1);
    assert!(vk.is_lost() && vk.cx.native_loss.get());
    assert_eq!((vk.flight.len(), vk.cx.live_pipelines()), (1, 3));
    assert_clean(vk, "a loss met again");
}

/// A pipeline whose preparation loses the device ends its batch behind the pipelines already
/// waiting. When one of those fails first, its failure is the frame's refusal, and the
/// generation is lost all the same.
#[test]
fn a_device_lost_preparing_a_pipeline_behind_a_failure_still_ends_the_generation() {
    use Command::CreateRenderPipeline;
    crate::model::select(Some(crate::model::Model::RenderPass1));
    let mut vk = open(None);
    crate::model::select(None);
    assert_eq!(vk.profile().rendering, Path::Legacy);
    // The first frame leaves the device the render pass of the fixture's format.
    let first = three();
    let mut replies = submitted(&mut vk, 1, &first);
    assert!(replies.iter().any(|r| r.body == ReplyBody::Committed));
    // Its readback is taken here, so the next frame's replies are that frame's alone.
    let deadline = Instant::now() + Duration::from_secs(30);
    while !replies
        .iter()
        .any(|r| matches!(r.body, ReplyBody::Readback { .. }))
    {
        assert!(Instant::now() < deadline);
        replies.extend(vk.poll());
    }
    let made = vk.cx.live_pipelines();
    // Then one pipeline more of that format, whose compilation fails, and one of another
    // format, whose render pass is where the device is lost.
    let like = first.commands.iter().find_map(|c| match c {
        CreateRenderPipeline(_, d) => Some(d.clone()),
        _ => None,
    });
    let mut other = like.clone().unwrap();
    other.targets[0].format = Format::Bgra8Unorm;
    let second = Frame {
        commands: vec![
            CreateRenderPipeline(Handle::new(8, 1), like.unwrap()),
            CreateRenderPipeline(Handle::new(9, 1), other),
        ],
        bytes: first.bytes.clone(),
    };
    {
        let mut trace = vk.cx.trace.borrow_mut();
        trace.pipelines = vec![(4, fails(vk::Result::ERROR_OUT_OF_HOST_MEMORY))];
        trace.faults = vec![(
            crate::ffi::Point::RenderPass,
            vk::Result::ERROR_DEVICE_LOST,
            1,
        )];
    }
    let replies = submitted(&mut vk, 2, &second);
    // The refusal of the earlier command, and behind it the loss its neighbour met.
    refused(&replies[..1], 0, "ERROR_OUT_OF_HOST_MEMORY");
    let lost = ReplyBody::DeviceLost { generation: 1 };
    assert!(
        replies.len() == 2 && replies[1].submission == SubmissionId(0) && replies[1].body == lost,
        "{replies:?}"
    );
    assert_eq!(vk.cx.trace.borrow().losses_observed, 1);
    assert!(vk.is_lost() && vk.cx.native_loss.get());
    assert_eq!(vk.cx.live_pipelines(), made);
    let empty = Frame {
        commands: vec![],
        bytes: vec![],
    };
    vk.submit(SubmissionId(3), &empty);
    refused(&vk.poll(), 0, "fix: recover and rebuild");
    assert_clean(vk, "lost preparing behind a failure");
}

/// LLP 1187 §3: a launch is warm when the driver reports every pipeline as served from the
/// cache whole. Stages served under a pipeline that was not are counted beside, and make no
/// launch warm.
#[test]
fn a_warm_launch_counts_the_pipelines_the_cache_served_whole() {
    let (_, baked) = launch();
    let mut cold = open(None);
    replay(&mut cold, SubmissionId(1), &baked);
    let saved = cold.save_pipeline_cache().unwrap();
    assert!(!cold.pipeline_cache().warm());
    let hit = Feedback::VALID | Feedback::APPLICATION_PIPELINE_CACHE_HIT;
    let all = u64::from(PIPELINES);
    // What the driver says of each pipeline and of each of its stages, and the count of
    // pipelines served whole and of pipelines served in every stage.
    for (whole, stage, hits, stage_hits) in [
        (Feedback::VALID, hit, 0, all),
        (hit, Feedback::VALID, all, 0),
        (hit, hit, all, all),
        (Feedback::empty(), hit, 0, all),
    ] {
        let mut warm = open(Some(&saved));
        let feedback = Dealt {
            feedback: Some((whole, stage)),
            ..Default::default()
        };
        warm.cx.trace.borrow_mut().pipelines = (1..=all).map(|n| (n, feedback)).collect();
        replay(&mut warm, SubmissionId(1), &baked);
        let report = warm.pipeline_cache().clone();
        assert!(report.loaded && report.created == all, "{report:?}");
        if warm.profile().feedback == crate::Path::Legacy {
            // No feedback is asked of a driver that reports none, and the launch is unread
            // by that name.
            assert_eq!((report.reported, report.hits, report.stage_hits), (0, 0, 0));
            assert!(!report.warm());
            let unread = warm.unread_warm_launch().unwrap();
            assert!(
                unread.contains("offers no VK_EXT_pipeline_creation_feedback"),
                "{unread}"
            );
            continue;
        }
        // Read in core, or below Vulkan 1.3 through the extension the profile enabled.
        let unread = warm.unread_warm_launch();
        assert_eq!(unread.is_none(), hits == all, "{unread:?}");
        if let Some(unread) = unread {
            let counted = format!("reported {hits} of {all} pipelines");
            assert!(unread.contains(&counted), "{unread}");
        }
        assert_eq!(
            (report.hits, report.stage_hits),
            (hits, stage_hits),
            "{whole:?} {stage:?}"
        );
        assert_eq!(report.warm(), hits == all, "{whole:?} {stage:?}");
    }
    // One pipeline of the twelve that the cache did not serve whole.
    let mut warm = open(Some(&saved));
    let dealt = |whole| Dealt {
        feedback: Some((whole, hit)),
        ..Default::default()
    };
    warm.cx.trace.borrow_mut().pipelines = (1..=all)
        .map(|n| (n, dealt(if n == 7 { Feedback::VALID } else { hit })))
        .collect();
    replay(&mut warm, SubmissionId(1), &baked);
    let report = warm.pipeline_cache();
    if warm.profile().feedback != crate::Path::Legacy {
        assert_eq!((report.hits, report.stage_hits), (all - 1, all));
    }
    assert!(!report.warm());
}

/// A driver that is asked for creation feedback may return no valid record of a pipeline, as
/// one below Vulkan 1.3 that offers the extension may. What it left unreported is not counted
/// as served from the cache, whatever the other bits of its record read as, and the launch is
/// unread by the count of the pipelines that were.
#[test]
fn seeded_driver_report_of_fewer_pipelines_than_it_made_leaves_the_warm_launch_unread() {
    // The driver's own reports are withheld for dealt ones, so no phone is given this test.
    crate::trace::injected();
    let (_, baked) = launch();
    let mut cold = open(None);
    replay(&mut cold, SubmissionId(1), &baked);
    let saved = cold.save_pipeline_cache().unwrap();
    let hit = Feedback::VALID | Feedback::APPLICATION_PIPELINE_CACHE_HIT;
    // A record that is not valid says nothing. Its other bits are undefined, and here they
    // read as a hit, as every stage's record does.
    let unreported = Feedback::APPLICATION_PIPELINE_CACHE_HIT;
    let all = u64::from(PIPELINES);
    for valid in [0, 5, all - 1] {
        let mut warm = open(Some(&saved));
        let dealt = |n| Dealt {
            feedback: Some((if n <= valid { hit } else { unreported }, hit)),
            ..Default::default()
        };
        warm.cx.trace.borrow_mut().pipelines = (1..=all).map(|n| (n, dealt(n))).collect();
        replay(&mut warm, SubmissionId(1), &baked);
        let report = counted(&warm);
        assert!(report.loaded && !report.warm(), "{report:?}");
        let unread = warm.unread_warm_launch().unwrap();
        if warm.profile().feedback == crate::Path::Legacy {
            // No feedback is asked of this driver, so none is dealt.
            assert!(unread.contains("offers no VK_EXT_pipeline_creation_feedback"));
            continue;
        }
        assert_eq!(
            (report.reported, report.hits, report.stage_hits),
            (valid, valid, all),
            "{valid}"
        );
        let named = format!("reported {valid} of {all} pipelines as served from the cache whole");
        assert!(unread.contains(&named), "{unread}");
        assert_clean(warm, "unreported pipelines");
    }
}

/// Saved bytes the envelope admits and the driver refuses: the device opens all the same,
/// with an empty cache, names the driver's result, and launches the same pixels.
#[test]
fn a_saved_cache_the_driver_refuses_opens_the_device_with_an_empty_cache() {
    let (_, baked) = launch();
    let mut cold = open(None);
    let first = replay(&mut cold, SubmissionId(1), &baked);
    let saved = cold.save_pipeline_cache().unwrap();
    crate::model::refuse_saved_cache(vk::Result::ERROR_INITIALIZATION_FAILED);
    let validation = std::env::var_os("EXACT_VULKAN_VALIDATION").is_some();
    let opened = VulkanDevice::open_cached(Capabilities::default(), validation, Some(&saved));
    // A refusal a device opened with no saved bytes would not have met.
    assert_eq!(crate::model::refused_saved_cache(), None);
    let mut d = opened.expect("the device opens with an empty cache");
    let report = d.pipeline_cache().clone();
    assert!(!report.loaded && !report.warm());
    let refusal = report.refusal.unwrap();
    assert!(
        refusal.contains("refused by the driver (ERROR_INITIALIZATION_FAILED)"),
        "{refusal}"
    );
    d.register(vec![draw_state_shader().1]).unwrap();
    let second = replay(&mut d, SubmissionId(1), &baked);
    assert_eq!(image(&second), image(&first));
    // What it saves next is a cache of its own, which loads.
    let again = d.save_pipeline_cache().unwrap();
    assert_clean(d, "driver refusal");
    assert!(open(Some(&again)).pipeline_cache().loaded);
}

/// A test that `injected-tests` does not name is refused by the seam before it is dealt
/// anything, so a test that injects a fault cannot go unlisted, and no phone is given it.
#[cfg(not(feature = "surface-tests"))]
#[test]
#[should_panic(expected = "is not named in gpu/vulkan/injected-tests")]
fn seeded_fault_dealt_to_a_test_the_list_does_not_name_is_refused() {
    crate::model::refuse_saved_cache(vk::Result::ERROR_INITIALIZATION_FAILED);
}

/// A driver's cache whose envelope would pass the limit is not saved: it is refused by name
/// on the count the driver gives, before its bytes are copied.
#[test]
fn a_pipeline_cache_past_the_envelope_s_limit_is_not_saved() {
    let mut vk = open(None);
    replay(&mut vk, SubmissionId(1), &launch().1);
    let saved = vk.save_pipeline_cache().unwrap();
    assert!(saved.len() <= crate::PIPELINE_CACHE_LIMIT);
    assert_eq!(vk.export_cache(saved.len()).unwrap(), saved);
    let refusal = vk.export_cache(saved.len() - 1).unwrap_err();
    let named = format!(
        "of {} driver bytes is over the envelope's limit of {} bytes",
        saved.len() - 72,
        saved.len() - 1
    );
    assert!(refusal.contains(&named), "{refusal}");
    assert!(vk.export_cache(0).is_err());
}
