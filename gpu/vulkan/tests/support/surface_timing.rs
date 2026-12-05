use super::*;
use exact_gpu_device::{
    FrameExecutor,
    Presentation::{self, NotReported, PresentSkipped, Presented},
};
use std::collections::BTreeMap;

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn a_plain_desktop_device_ignores_timing_in_a_build_with_pacing() {
    use crate::presentation_mode::Plain;

    assert_eq!(std::mem::size_of::<Plain>(), 0);
    assert!(std::mem::size_of::<VulkanDevice>() < std::mem::size_of::<PacedVulkanDevice>());
    let mut device = open(true, false);
    install_timing(&device, false);
    let window = Rc::new(ffi::Window::default());
    window.attach_with(&mut device, ID, SIZE, RGBA, ()).unwrap();
    assert!(
        device.cx.display_timing(),
        "timing must be available at the boundary"
    );

    for id in 1..=8 {
        let replies = if id == 1 {
            first(&mut device, id, 0, SIZE, &[0])
        } else {
            next(&mut device, id, 0, &[0])
        };
        assert_eq!(answers(replies).collect::<Vec<_>>(), [(id, NotReported)]);
        assert!(device.poll().is_empty());
    }
    boundary(&device, |b| {
        let timing = b.timing.as_ref().unwrap();
        assert_eq!((timing.presents, timing.calls), (0, 0));
    });
    device.detach_surface(ID).unwrap();
    assert!(device.poll().is_empty());
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn paced_presents_without_display_timing_answer_immediately() {
    for windows in [1, 8] {
        let mut device = android();
        assert!(!device.cx.display_timing());
        for id in (0..windows).map(SurfaceId) {
            Rc::new(ffi::Window::default())
                .attach_with(&mut device, id, SIZE, RGBA, ())
                .unwrap();
            device.mode.queues.entry(id.0).or_default().tag();
        }

        let mut work = setup_as(0, SIZE, 1, RGBA);
        work.commands.push(target(ID.0, 0, 1));
        let began = Instant::now();
        device.submit(SubmissionId(1), &work);
        committed(&device.replies, 1);
        assert_eq!(
            answers(device.replies.clone()).collect::<Vec<_>>(),
            [(1, NotReported)]
        );
        assert_eq!(device.pending_timings(), 0);
        let lookups = {
            let trace = device.cx.trace.borrow();
            (trace.receipt_picture_lookups, trace.receipt_queue_lookups)
        };
        assert_eq!(lookups, (0, 0), "untimed picture and queue receipt lookups");
        eprintln!(
            "{windows} untimed windows, {lookups:?} receipt lookups, {:?}",
            began.elapsed()
        );
        clean(device);
    }
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn frame_rate_reaches_the_requested_native_window() {
    use std::num::NonZeroU32;

    let mut device = android();
    let mut executor = crate::VulkanFrameExecutor::with_source(
        crate::pacing::tests::Source::default(),
        Default::default(),
        true,
        Some(SurfacePlatform::Headless),
    );
    let requests = [SurfaceId(1), SurfaceId(2)].map(|id| {
        let requests = Rc::new(RefCell::new(Vec::<NonZeroU32>::new()));
        Rc::new(ffi::Window::default())
            .attach_with(&mut device, id, SIZE, RGBA, requests.clone())
            .unwrap();
        requests
    });
    let rate = NonZeroU32::new(30).unwrap();
    executor.rate(&mut device, SurfaceId(2), rate).unwrap();
    assert_eq!(
        [requests[0].take(), requests[1].take()],
        [vec![], vec![rate]],
        "only the requested native window receives the rate"
    );
    clean(device);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn detached_window_rate_is_refused_without_changing_the_live_rate_cap() {
    use exact_gpu_device::{NoticeWake, Wait};
    use std::num::NonZeroU32;

    let mut device = android();
    let source = crate::pacing::tests::Source::default();
    let mut executor = crate::VulkanFrameExecutor::with_source(
        source.clone(),
        Default::default(),
        true,
        Some(SurfacePlatform::Headless),
    );
    let [a, b] = [SurfaceId(1), SurfaceId(2)];
    let requests = Rc::new(RefCell::new(Vec::<NonZeroU32>::new()));
    Rc::new(ffi::Window::default())
        .attach_with(&mut device, a, SIZE, RGBA, requests.clone())
        .unwrap();
    Rc::new(ffi::Window::default())
        .attach_with(&mut device, b, SIZE, RGBA, ())
        .unwrap();
    let rate = NonZeroU32::new(60).unwrap();
    executor.rate(&mut device, a, rate).unwrap();
    device.detach_surface(b).unwrap();

    let wake = NoticeWake::default();
    wake.bind();
    executor.updates(true).unwrap();
    assert!(source.offer(0, 40_000_000, 20_000_000));
    assert!(matches!(
        executor.wait(&wake, None, 0).unwrap(),
        Wait::Update { .. }
    ));
    let refused = executor.rate(&mut device, b, NonZeroU32::new(30).unwrap());
    assert!(source.offer(1, 50_000_000, 20_000_000));
    assert!(matches!(executor.wait(&wake, None, 0).unwrap(), Wait::Rest));
    assert!(source.offer(2, 60_000_000, 20_000_000));
    let next = executor.wait(&wake, None, 0).unwrap();

    assert!(refused.unwrap_err().contains("unknown Vulkan surface 2"));
    assert!(
        matches!(
            next,
            Wait::Update {
                target: 60_000_000,
                ..
            }
        ),
        "A must retain its 60 Hz cap"
    );
    assert_eq!(requests.take(), [rate]);
    device.offscreen_target(b, SIZE).unwrap();
    executor
        .rate(&mut device, b, NonZeroU32::new(30).unwrap())
        .unwrap();
    assert!(requests.borrow().is_empty());
    assert!(source.offer(3, 80_000_000, 20_000_000));
    assert!(matches!(executor.wait(&wake, None, 0).unwrap(), Wait::Rest));
    clean(device);
}

fn install_timing<M: Mode>(d: &GraphicsQueue<M>, muted: bool) {
    boundary(d, |b| {
        let mut timing = crate::surface_boundary::TimingScript::default();
        timing.muted = muted;
        b.timing = Some(timing);
    });
}

fn now(d: &PacedVulkanDevice, at: u64) {
    boundary(d, |b| b.timing.as_mut().unwrap().now = at);
}

fn submit(d: &mut PacedVulkanDevice, id: u64) -> Vec<Reply> {
    let generation = d.generation();
    d.submit(SubmissionId(id), &frame(vec![target(0, 0, generation)]));
    let replies = output(d);
    committed(&replies, id);
    replies
}

fn answers(replies: Vec<Reply>) -> impl Iterator<Item = (u64, Presentation)> {
    replies.into_iter().filter_map(|r| match r.body {
        ReplyBody::Presentation(answer) => Some((r.submission.0, answer)),
        _ => None,
    })
}

fn record(ledger: &mut BTreeMap<u64, Presentation>, replies: Vec<Reply>) {
    for (id, reply) in answers(replies) {
        assert!(
            ledger.insert(id, reply).is_none(),
            "double timing answer for picture {id}"
        );
    }
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn timing_reports_each_picture_once_on_the_android_double() {
    check_schedule(TimingSeed::None);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
#[should_panic(expected = "without extra timing queries")]
fn seeded_extra_timing_queries_are_refused() {
    check_schedule(TimingSeed::ExtraQuery);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
#[should_panic(expected = "timing for picture 1 of 600")]
fn seeded_omitting_the_present_times_node_is_refused() {
    check_schedule(TimingSeed::OmitTimes);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
#[should_panic(expected = "serial presents must call vkCreateCommandPool once")]
fn seeded_delayed_recycling_allocates_an_extra_command_pool() {
    check_schedule(TimingSeed::DelayRecycling);
}

fn counted_poll(d: &mut PacedVulkanDevice) -> Vec<Reply> {
    let calls = |d: &PacedVulkanDevice| boundary(d, |b| b.timing.as_ref().unwrap().calls);
    let pending = d.pending_timings();
    let before = calls(d);
    let replies = d.poll();
    assert!(
        calls(d) - before <= usize::from(pending != 0),
        "each poll must run without extra timing queries (pending: {pending})"
    );
    replies
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn timing_queries_each_pending_chain_and_leaves_drained_chains_alone() {
    check_simultaneous_chains(false, false);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
#[should_panic(expected = "raw timing query delta per chain")]
fn seeded_extra_query_on_one_of_two_pending_chains_is_refused() {
    check_simultaneous_chains(true, false);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
#[should_panic(expected = "each presented swapchain must be released once")]
fn seeded_missing_release_on_one_of_two_pending_chains_is_refused() {
    check_simultaneous_chains(false, true);
}

fn check_simultaneous_chains(extra_query: bool, omit_release: bool) {
    use crate::surface_boundary::Event;
    let mut d = android();
    install_timing(&d, true);
    for id in [ID, SurfaceId(1)] {
        Rc::new(ffi::Window::default())
            .attach_with(&mut d, id, SIZE, RGBA, ())
            .unwrap();
    }

    let mut work = setup_as(0, SIZE, 1, RGBA);
    work.commands.push(target(0, 0, 1));
    d.submit(SubmissionId(1), &work);
    now(&d, 1_000);
    d.submit(SubmissionId(2), &frame(vec![target(1, 0, 1)]));
    d.cx.idle().unwrap();
    let chains = boundary(&d, |b| {
        b.timing.as_mut().unwrap().extra_query = extra_query;
        b.events
            .iter()
            .filter_map(|event| match event {
                Event::Present(chain, ..) => Some(*chain),
                _ => None,
            })
            .collect::<Vec<_>>()
    });
    let chains: [_; 2] = chains.try_into().unwrap();
    assert_ne!(chains[0], chains[1]);
    let calls = |d: &PacedVulkanDevice| {
        boundary(d, |b| {
            let by_chain = &b.timing.as_ref().unwrap().calls_by_chain;
            chains.map(|chain| by_chain.get(&chain).copied().unwrap_or_default())
        })
    };

    for (at, pending, expected_delta, answer) in [
        (1_000, 2, [1, 1], None),
        (2_000_000_000, 2, [1, 1], Some((1, NotReported))),
        (2_000_000_001, 1, [0, 1], None),
        (2_000_001_000, 1, [0, 1], Some((2, NotReported))),
        (2_000_001_001, 0, [0, 0], None),
    ] {
        now(&d, at);
        assert_eq!(d.pending_timings(), pending);
        let before = calls(&d);
        let replies = d.poll();
        let after = calls(&d);
        assert_eq!(
            [after[0] - before[0], after[1] - before[1]],
            expected_delta,
            "raw timing query delta per chain at {at}"
        );
        assert_eq!(
            answers(replies).collect::<Vec<_>>(),
            answer.into_iter().collect::<Vec<_>>()
        );
    }
    let trace = d.cx.trace.clone();
    clean(d);
    let trace = trace.borrow();
    let b = trace.boundary.as_ref().unwrap();
    assert!(
        b.timing.as_ref().unwrap().calls_by_chain.is_empty(),
        "released swapchains must leave no timing query history"
    );
    let releases = b
        .release_rules(b.events.iter().filter(|event| {
            !omit_release || !matches!(event, Event::Release(chain, _) if *chain == chains[0])
        }))
        .unwrap();
    for chain in chains {
        assert_eq!(
            releases
                .iter()
                .filter(|(released, _)| *released == chain)
                .count(),
            1,
            "each presented swapchain must be released once: {chain:?}"
        );
    }
}

#[derive(Clone, Copy)]
enum TimingSeed {
    None,
    ExtraQuery,
    OmitTimes,
    DelayRecycling,
}

fn check_schedule(seed: TimingSeed) {
    // At most one timing query per picture poll and one at final expiry,
    // ten records per query, and ten retained entries at either size.
    for pictures in [74, 600] {
        let mut d = android();
        install_timing(&d, false);
        boundary(&d, |b| {
            let timing = b.timing.as_mut().unwrap();
            timing.omit_times = matches!(seed, TimingSeed::OmitTimes) && pictures == 600;
            timing.extra_query = matches!(seed, TimingSeed::ExtraQuery);
        });
        let window = Rc::new(ffi::Window::default());
        window.attach_with(&mut d, ID, SIZE, RGBA, ()).unwrap();
        assert!(d.profile().display_timing);
        d.cx.trace.borrow_mut().read_surface = false;
        let mut ledger = BTreeMap::new();
        let mut maximum = 0;
        let began = Instant::now();
        #[cfg(debug_assertions)]
        d.cx.laps.start();
        assert!(counted_poll(&mut d).is_empty());
        assert!(counted_poll(&mut d).is_empty());
        for id in 1..=pictures {
            now(&d, id * 1_000_000);
            let mut work = if id == 1 {
                setup_as(0, SIZE, 1, RGBA)
            } else {
                frame(vec![])
            };
            work.commands.push(target(0, 0, 1));
            d.submit(SubmissionId(id), &work);
            d.cx.idle().unwrap();
            if matches!(seed, TimingSeed::DelayRecycling) && id <= 2 {
                d.cx.trace.borrow_mut().hold = id == 1;
            }
            let replies = counted_poll(&mut d);
            committed(&replies, id);
            record(&mut ledger, replies);
            maximum = maximum.max(d.pending_timings());
            assert!(maximum <= 10, "timing queue exceeded ten");
        }
        let pools = {
            let trace = d.cx.trace.borrow();
            let pools = trace.command_pool_flags.len();
            assert_eq!(
                pools, 1,
                "serial presents must call vkCreateCommandPool once"
            );
            assert_eq!(
                trace.command_pool_flags,
                [vk::CommandPoolCreateFlags::empty()]
            );
            pools
        };
        #[cfg(debug_assertions)]
        {
            use crate::laps::Call;
            let calls = d.cx.laps.stop().calls;
            let allocations = calls[Call::Allocate as usize];
            assert_eq!(allocations, 1, "serial presents reuse one command buffer");
            assert_eq!(calls[Call::BeginBuffer as usize], pictures);
            let pool = [Call::CreatePool, Call::ResetPool, Call::DestroyPool];
            assert_eq!(
                pool.map(|call| calls[call as usize]),
                [1, pictures - 1, 0],
                "serial presents create one pool and reset it for each later picture"
            );
            eprintln!("{pictures} serial presents, {allocations} command buffer allocation");
        }
        assert!(d.pending_timings() >= 5, "tail did not wait for timing");
        let before_expiry = ledger.len();
        now(&d, pictures * 1_000_000 + 2_000_000_000);
        record(&mut ledger, counted_poll(&mut d));
        d.detach_surface(ID).unwrap();
        record(&mut ledger, counted_poll(&mut d));
        assert_eq!(ledger.len(), pictures as usize);
        assert!(before_expiry < ledger.len(), "tail did not exercise expiry");
        for id in 1..=pictures {
            let expected = if id <= pictures - 5 && id % 17 != 0 {
                Presented {
                    at: crate::surface_boundary::TimingScript::actual(id),
                }
            } else {
                NotReported
            };
            assert_eq!(
                ledger[&id], expected,
                "timing for picture {id} of {pictures}"
            );
        }
        let (presents, queries, returned) = boundary(&d, |b| {
            let t = b.timing.as_ref().unwrap();
            (t.presents, t.calls, t.returned)
        });
        assert_eq!(presents, pictures as usize);
        assert_eq!(
            queries,
            pictures as usize + 1,
            "expected one driver query per poll without extra timing queries"
        );
        assert!(returned <= 10 * queries);
        let trace = d.cx.trace.borrow();
        assert_eq!(
            (trace.receipt_picture_lookups, trace.receipt_queue_lookups),
            (presents, presents)
        );
        eprintln!(
            "{presents} pictures, {pools} command pool creation, {queries} timing queries, {returned} records, peak {maximum} pending, {:?}",
            began.elapsed()
        );
    }
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn timing_full_queue_eviction_and_exact_frame_expiry_are_terminal_once() {
    check_expiry(|_| {});
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
#[should_panic(expected = "expired present must be NotReported")]
fn seeded_expired_picture_marked_skipped_is_refused() {
    check_expiry(|batch| {
        for reply in batch {
            if reply.body == ReplyBody::Presentation(NotReported) {
                reply.body = ReplyBody::Presentation(PresentSkipped);
            }
        }
    });
}

fn check_expiry(change: impl FnOnce(&mut Vec<Reply>)) {
    let mut d = android();
    install_timing(&d, true);
    let window = Rc::new(ffi::Window::default());
    window.attach_with(&mut d, ID, SIZE, RGBA, ()).unwrap();
    let source = crate::pacing::tests::Source::default();
    let executor = crate::VulkanFrameExecutor::with_source(
        source.clone(),
        Default::default(),
        false,
        Some(SurfacePlatform::Headless),
    );
    let mut all = BTreeMap::new();
    now(&d, 25);
    record(&mut all, first(&mut d, 1, 0, SIZE, &[0]));
    for id in 2..=11 {
        record(&mut all, submit(&mut d, id));
        assert!(d.pending_timings() <= 10, "timing queue exceeded ten");
    }
    assert_eq!(all, BTreeMap::from([(1, NotReported)]));
    assert_eq!(executor.expires(&d, SubmissionId(1), 17), 17);
    let expiry = executor.expires(&d, SubmissionId(2), 20);
    assert_eq!(expiry, 2_000_000_020);
    source.at(25);
    assert_eq!(executor.poll_by(&d), Some(expiry));
    source.at(26);
    assert_eq!(executor.poll_by(&d), Some(expiry));
    now(&d, expiry - 1);
    assert_eq!(answers(d.poll()).count(), 0);
    assert_eq!(executor.poll_by(&d), Some(expiry));
    now(&d, expiry);
    let mut expired = d.poll();
    change(&mut expired);
    let expired: Vec<_> = answers(expired).collect();
    assert_eq!(
        expired,
        [(2, NotReported)],
        "expired present must be NotReported"
    );
    assert!(all.insert(expired[0].0, expired[0].1.clone()).is_none());

    for id in 3..=11 {
        assert_eq!(executor.expires(&d, SubmissionId(id), 25), 2_000_000_025);
    }
    now(&d, expiry + 5);
    record(&mut all, d.poll());
    assert_eq!(all, (1..=11).map(|id| (id, NotReported)).collect());
    assert_eq!(d.pending_timings(), 0);
    assert!(executor.poll_by(&d).is_none());
    let queries = |d: &PacedVulkanDevice| boundary(d, |b| b.timing.as_ref().unwrap().calls);
    let before = queries(&d);
    assert_eq!(answers(submit(&mut d, 12)).count(), 0);
    assert_eq!(
        queries(&d),
        before + 1,
        "a new present must resume timing queries"
    );
    now(&d, expiry + 5 + 2_000_000_000);
    assert_eq!(answers(d.poll()).collect::<Vec<_>>(), [(12, NotReported)]);
    d.detach_surface(ID).unwrap();
    assert_eq!(answers(d.poll()).count(), 0);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn timing_available_at_the_expiry_poll_is_reported_before_expiration() {
    let mut d = android();
    install_timing(&d, true);
    Rc::new(ffi::Window::default())
        .attach_with(&mut d, ID, SIZE, RGBA, ())
        .unwrap();
    now(&d, 25);
    assert_eq!(answers(first(&mut d, 1, 0, SIZE, &[0])).count(), 0);
    for id in 2..=6 {
        assert_eq!(answers(submit(&mut d, id)).count(), 0);
    }
    assert!(d.flight.is_empty());
    let executor = crate::VulkanFrameExecutor::with_source(
        crate::pacing::tests::Source::default(),
        Default::default(),
        false,
        Some(SurfacePlatform::Headless),
    );
    let expiry = executor.poll_by(&d).unwrap();
    assert_eq!(expiry, 2_000_000_025);
    let queries = boundary(&d, |b| {
        let timing = b.timing.as_mut().unwrap();
        timing.now = expiry;
        timing.muted = false;
        timing.calls
    });
    let mut replies = BTreeMap::new();
    record(&mut replies, d.poll());
    assert_eq!(
        replies[&1],
        Presented {
            at: crate::surface_boundary::TimingScript::actual(1)
        }
    );
    assert_eq!(replies.len(), 6);
    assert!((2..=6).all(|id| replies[&id] == NotReported));
    assert_eq!(
        boundary(&d, |b| b.timing.as_ref().unwrap().calls),
        queries + 1
    );
    assert!(d.poll().is_empty());
    assert!(executor.poll_by(&d).is_none());
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn executor_recovery_answers_each_pending_picture_in_its_original_generation() {
    for mismatch in [false, true] {
        let mut d = android();
        install_timing(&d, true);
        let window = Rc::new(ffi::Window::default());
        window.attach_with(&mut d, ID, SIZE, RGBA, ()).unwrap();
        assert_eq!(answers(first(&mut d, 1, 0, SIZE, &[0])).count(), 0);
        assert_eq!(answers(submit(&mut d, 2)).count(), 0);
        assert_eq!(d.pending_timings(), 2);
        let mut executor = crate::VulkanFrameExecutor::with_source(
            crate::pacing::tests::Source::default(),
            Default::default(),
            false,
            Some(SurfacePlatform::Headless),
        );
        let mut replacement = if mismatch {
            let refusal = executor.recover(Some(d), 3).err().unwrap();
            assert!(refusal.contains("generation 1 cannot serve generation 3"));
            executor.recover(None, 2).unwrap()
        } else {
            executor.recover(Some(d), 2).unwrap()
        };
        assert_eq!(replacement.generation(), 2);
        assert!(replacement.surfaces.is_empty());
        assert_eq!(executor.poll_by(&replacement), Some(0));
        let replies: Vec<_> = replacement
            .poll()
            .into_iter()
            .map(|r| (r.generation, r.submission.0, r.body))
            .collect();
        assert_eq!(
            replies,
            [
                (1, 1, ReplyBody::Presentation(NotReported)),
                (1, 2, ReplyBody::Presentation(NotReported)),
            ]
        );
        assert!(replacement.poll().is_empty());
    }
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn executor_window_end_returns_terminal_receipts_before_drop() {
    check_executor_window_end(true);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn terminal_close_reaps_the_window_retained_after_recovery_oom() {
    let mut device = android();
    install_timing(&device, true);
    let trace = device.cx.trace.clone();
    let dropped = Rc::new(Cell::new(None));
    Rc::new(ffi::Window::default())
        .attach_with(
            &mut device,
            ID,
            SIZE,
            RGBA,
            Held {
                trace: trace.clone(),
                at: dropped.clone(),
            },
        )
        .unwrap();
    assert_eq!(answers(first(&mut device, 1, 0, SIZE, &[0])).count(), 0);
    arm(
        &device,
        Point::Idle,
        0,
        vk::Result::ERROR_OUT_OF_HOST_MEMORY,
    );
    let mut executor = crate::VulkanFrameExecutor::with_source(
        crate::pacing::tests::Source::default(),
        Default::default(),
        true,
        Some(SurfacePlatform::Headless),
    );
    let refusal = executor.recover(Some(device), 2).err().unwrap();
    assert!(refusal.contains("ERROR_OUT_OF_HOST_MEMORY"), "{refusal}");
    assert_eq!(dropped.get(), None);
    let replies = executor.close_retained_generation();
    assert!(
        dropped.get().is_some(),
        "terminal close left the window retained"
    );
    assert_eq!(answers(replies).collect::<Vec<_>>(), [(1, NotReported)]);
    assert!(executor.close_retained_generation().is_empty());
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
#[should_panic(expected = "window end must return the queued picture before drop")]
fn seeded_window_end_discards_terminal_receipts() {
    check_executor_window_end(false);
}

fn check_executor_window_end(collect_receipts: bool) {
    let mut device = android();
    install_timing(&device, true);
    Rc::new(ffi::Window::default())
        .attach_with(&mut device, ID, SIZE, RGBA, ())
        .unwrap();
    assert_eq!(answers(first(&mut device, 1, 0, SIZE, &[0])).count(), 0);
    device.submit(SubmissionId(2), &frame(vec![target(0, 7, 1)]));
    assert!(matches!(
        device.poll().as_slice(),
        [Reply {
            submission: SubmissionId(2),
            body: ReplyBody::Refused(_),
            ..
        }]
    ));
    assert_eq!(device.pending_timings(), 1);
    let mut executor = crate::VulkanFrameExecutor::with_source(
        crate::pacing::tests::Source::default(),
        Default::default(),
        false,
        Some(SurfacePlatform::Headless),
    );
    let replies = if collect_receipts {
        executor.end_generation(&mut device)
    } else {
        device.poll()
    };
    assert_eq!(
        replies,
        [Reply {
            generation: 1,
            submission: SubmissionId(1),
            body: ReplyBody::Presentation(NotReported)
        }],
        "window end must return the queued picture before drop"
    );
    assert!(executor.end_generation(&mut device).is_empty());
    clean(device);
    assert!(executor.recover(None, 1).is_err());
    let mut next = executor.recover(None, 2).unwrap();
    assert!(next.poll().is_empty());
    clean(next);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn window_end_publishes_a_present_fault_queued_behind_unfinished_work() {
    check_window_end_fault(true, trace::Seed::None);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
#[should_panic(expected = "window end must return the deferred present fault")]
fn seeded_window_end_drops_a_deferred_present_fault() {
    check_window_end_fault(false, trace::Seed::None);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
#[should_panic(
    expected = "window end must return the deferred present fault after its work's readback"
)]
fn seeded_window_end_gives_up_its_closure_at_a_transient_failure() {
    check_window_end_fault(true, trace::Seed::OneClosureAttempt);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
#[should_panic(expected = "a generation its window end closed must drop whole")]
fn seeded_window_end_leaves_its_closed_chains_to_the_drop() {
    check_window_end_fault(true, trace::Seed::KeepClosedChains);
}

fn check_window_end_fault(closure: bool, seed: trace::Seed) {
    // The second leg fails the closure's first queue wait, transiently.
    for idle_oom in [false, true] {
        window_end_fault(closure, seed, idle_oom);
    }
}

fn window_end_fault(closure: bool, seed: trace::Seed, idle_oom: bool) {
    let mut device = android();
    device.cx.trace.borrow_mut().seed = seed;
    Rc::new(ffi::Window::default())
        .attach_with(&mut device, ID, SIZE, RGBA, ())
        .unwrap();
    arm(
        &device,
        Point::Present,
        0,
        vk::Result::ERROR_OUT_OF_HOST_MEMORY,
    );
    let mut work = setup_as(0, SIZE, 1, RGBA);
    work.commands.push(target(0, 0, 1));
    device.cx.trace.borrow_mut().hold = true;
    device.submit(SubmissionId(1), &work);
    assert_eq!(
        device.faults.len(),
        1,
        "the present fault waits for its work"
    );
    device.submit(SubmissionId(2), &frame(vec![target(0, 7, 1)]));
    let before = device.poll();
    assert!(
        before
            .iter()
            .any(|r| r.submission == SubmissionId(2) && matches!(r.body, ReplyBody::Refused(_))),
        "{before:?}"
    );
    assert!(
        before
            .iter()
            .all(|r| !matches!(r.body, ReplyBody::Fault { .. } | ReplyBody::Readback { .. }))
    );
    let mut executor = crate::VulkanFrameExecutor::with_source(
        crate::pacing::tests::Source::default(),
        Default::default(),
        false,
        Some(SurfacePlatform::Headless),
    );
    if idle_oom {
        arm(
            &device,
            Point::Idle,
            0,
            vk::Result::ERROR_OUT_OF_HOST_MEMORY,
        );
    }
    let replies = if closure {
        executor.end_generation(&mut device)
    } else {
        // The window end that took the replies without closing the generation.
        device.flush_all_timings();
        std::mem::take(&mut device.replies)
    };
    if idle_oom && closure {
        let fired = device.cx.trace.borrow().boundary.as_ref().unwrap().armed;
        assert_eq!(fired, None, "the closure's queue wait failed once");
    }
    let readback = replies
        .iter()
        .position(|r| matches!(r.body, ReplyBody::Readback { id: 1, .. }));
    let faults: Vec<_> = replies
        .iter()
        .enumerate()
        .filter_map(|(i, r)| match &r.body {
            ReplyBody::Fault {
                command_index,
                reason,
            } => Some((i, r.submission, *command_index, reason.as_str())),
            _ => None,
        })
        .collect();
    assert!(
        matches!(faults.as_slice(), [(i, SubmissionId(1), Some(5), reason)]
            if reason.contains("ERROR_OUT_OF_HOST_MEMORY") && readback.is_some_and(|r| r < *i)),
        "window end must return the deferred present fault after its work's readback: {replies:?}"
    );
    assert!(executor.end_generation(&mut device).is_empty());
    // The drop comes after the deadline it shares with the window end. A generation the
    // end closed leaves it nothing to wait for or give up.
    let until = device
        .mode
        .drop_deadline
        .expect("the window end keeps its deadline");
    std::thread::sleep(until.saturating_duration_since(Instant::now()));
    let cx = device.cx.clone();
    let log = cx.diagnostic_log();
    drop(device);
    let trace = cx.trace.borrow();
    let boundary = trace.boundary.as_ref().unwrap();
    assert!(
        !boundary.abandoned,
        "a generation its window end closed must drop whole"
    );
    boundary.check_releases().unwrap();
    drop(trace);
    drop(cx);
    assert!(log.lock().unwrap().is_empty(), "{:?}", log.lock().unwrap());
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn a_window_end_and_the_drop_after_it_share_one_deadline() {
    check_shared_deadline(false, trace::Seed::None);
    check_shared_deadline(true, trace::Seed::None);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
#[should_panic(expected = "the window end and the device's drop must share one deadline")]
fn seeded_drop_after_a_window_end_waits_a_deadline_of_its_own() {
    check_shared_deadline(false, trace::Seed::FreshDropDeadline);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
#[should_panic(expected = "the window end and the device's drop must share one deadline")]
fn seeded_drop_after_a_retained_close_waits_a_deadline_of_its_own() {
    check_shared_deadline(true, trace::Seed::FreshDropDeadline);
}

/// A queue that never answers its idle wait: the window end and the drop after it give
/// the generation up within one bound, by `end_generation` or by the close of a device a
/// refused recovery retained.
fn check_shared_deadline(retained: bool, seed: trace::Seed) {
    use std::sync::mpsc;
    let mut device = android();
    device.cx.trace.borrow_mut().seed = seed;
    let trace = device.cx.trace.clone();
    Rc::new(ffi::Window::default())
        .attach_with(&mut device, ID, SIZE, RGBA, ())
        .unwrap();
    committed(&first(&mut device, 1, 0, SIZE, &[0]), 1);
    let (entered, reached) = mpsc::channel();
    let (release, held) = mpsc::channel();
    trace.borrow_mut().boundary.as_mut().unwrap().idle_return = Some((entered, held));
    let mut executor = crate::VulkanFrameExecutor::with_source(
        crate::pacing::tests::Source::default(),
        Default::default(),
        false,
        Some(SurfacePlatform::Headless),
    );
    let began = if retained {
        let refusal = executor.recover(Some(device), 2).err().unwrap();
        assert!(refusal.contains("did not close (TIMEOUT)"), "{refusal}");
        let began = Instant::now();
        executor.close_retained_generation();
        began
    } else {
        let began = Instant::now();
        executor.end_generation(&mut device);
        drop(device);
        began
    };
    let elapsed = began.elapsed();
    reached.recv_timeout(Duration::from_secs(2)).unwrap();
    release.send(()).unwrap();
    assert!(trace.borrow().boundary.as_ref().unwrap().abandoned);
    assert!(elapsed >= present::BOUND, "{elapsed:?}");
    assert!(
        elapsed < present::BOUND * 3 / 2,
        "the window end and the device's drop must share one deadline: {elapsed:?}"
    );
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn timing_refusal_abort_resize_suboptimal_and_detach() {
    check_retirement(|_| {});
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
#[should_panic(expected = "detach must answer a picture once")]
fn seeded_detach_double_answer_is_refused() {
    check_retirement(|batch| {
        if let Some(reply) = batch
            .iter()
            .find(|r| matches!(r.body, ReplyBody::Presentation(_)))
        {
            batch.push(reply.clone());
        }
    });
}

fn check_retirement(change: impl FnOnce(&mut Vec<Reply>)) {
    use surface_boundary::{Event, Profile};
    let mut d = android();
    install_timing(&d, true);
    let window = Rc::new(ffi::Window::default());
    window.attach_with(&mut d, ID, SIZE, RGBA, ()).unwrap();
    assert_eq!(answers(first(&mut d, 1, 0, SIZE, &[0])).count(), 0);
    assert_eq!(d.pending_timings(), 1);

    // Refusing a malformed frame or aborting a native recording leaves the
    // earlier pending picture alone and creates no timing for the failed one.
    d.submit(SubmissionId(2), &frame(vec![target(0, 99, 1)]));
    let refused = output(&mut d);
    assert!(
        refused
            .iter()
            .any(|r| matches!(r.body, ReplyBody::Refused(_)))
    );
    assert_eq!(answers(refused).count(), 0);
    boundary(&d, |b| {
        b.armed = Some((Point::End, 0, vk::Result::ERROR_OUT_OF_HOST_MEMORY))
    });
    d.submit(SubmissionId(3), &frame(vec![target(0, 0, 1)]));
    let aborted = output(&mut d);
    assert!(
        aborted
            .iter()
            .any(|r| matches!(r.body, ReplyBody::Refused(_))),
        "{aborted:?}"
    );
    assert_eq!(answers(aborted).count(), 0);
    assert_eq!(d.pending_timings(), 1);
    assert_eq!(boundary(&d, |b| b.timing.as_ref().unwrap().presents), 1);

    let changes = |d: &PacedVulkanDevice| {
        boundary(d, |b| {
            b.events
                .iter()
                .filter(|event| matches!(event, Event::NewChain(..)))
                .count()
        })
    };
    let count = changes(&d);
    assert!(d.resize_surface(ID, RESIZED).is_err());
    assert_eq!(d.pending_timings(), 1);
    assert_eq!(changes(&d), count);
    d.resize_surface(ID, SIZE).unwrap();
    assert_eq!(
        answers(output(&mut d)).collect::<Vec<_>>(),
        [(1, NotReported)]
    );
    assert_eq!(changes(&d), count + 1);
    assert_eq!(d.pending_timings(), 0);

    boundary(&d, |b| {
        assert_eq!(b.profile, Profile::Android);
        b.armed = Some((Point::Present, 0, vk::Result::SUBOPTIMAL_KHR));
    });
    assert_eq!(answers(submit(&mut d, 4)).count(), 0);
    assert_eq!(
        answers(submit(&mut d, 5)).collect::<Vec<_>>(),
        [(4, NotReported)]
    );
    assert_eq!(d.pending_timings(), 1);

    boundary(&d, |b| {
        b.armed = Some((Point::Idle, 0, vk::Result::ERROR_OUT_OF_HOST_MEMORY))
    });
    assert!(d.detach_surface(ID).is_err());
    assert_eq!(d.pending_timings(), 1);
    assert_eq!(answers(d.poll()).count(), 0);

    d.detach_surface(ID).unwrap();
    let mut detached = output(&mut d);
    change(&mut detached);
    assert_eq!(
        answers(detached).collect::<Vec<_>>(),
        [(5, NotReported)],
        "detach must answer a picture once"
    );
    assert_eq!(d.pending_timings(), 0);
    assert_eq!(answers(d.poll()).count(), 0);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn timing_absent_reports_committed_pictures_immediately() {
    let mut d = android();
    let window = Rc::new(ffi::Window::default());
    window.attach_with(&mut d, ID, SIZE, RGBA, ()).unwrap();
    assert!(
        !d.profile().display_timing,
        "requires a software driver without VK_GOOGLE_display_timing"
    );
    assert_eq!(
        answers(first(&mut d, 1, 0, SIZE, &[0])).collect::<Vec<_>>(),
        [(1, NotReported)]
    );
    assert_eq!(
        answers(submit(&mut d, 2)).collect::<Vec<_>>(),
        [(2, NotReported)]
    );
    assert_eq!(d.pending_timings(), 0);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn a_lost_generation_answers_pending_timing_and_stops_polling() {
    let mut device = android();
    install_timing(&device, true);
    let window = Rc::new(ffi::Window::default());
    window.attach_with(&mut device, ID, SIZE, RGBA, ()).unwrap();
    let executor = crate::VulkanFrameExecutor::with_source(
        crate::pacing::tests::Source::default(),
        Default::default(),
        false,
        Some(SurfacePlatform::Headless),
    );
    let mut first = setup_as(0, SIZE, 1, RGBA);
    first.commands.push(target(0, 0, 1));
    device.cx.trace.borrow_mut().hold = true;
    device.submit(SubmissionId(1), &first);
    assert_eq!(executor.poll_by(&device), Some(0));
    committed(&device.poll(), 1);
    assert_eq!(device.pending_timings(), 1);
    assert!(executor.poll_by(&device).is_some());
    device.lose_device();
    assert_eq!(executor.poll_by(&device), Some(0));
    assert_eq!(
        answers(device.poll()).collect::<Vec<_>>(),
        [(1, NotReported)]
    );
    assert_eq!(device.pending_timings(), 0);
    assert_eq!(
        device.flight.len(),
        1,
        "the double must hold a submission to check polling"
    );
    assert_eq!(
        executor.poll_by(&device),
        None,
        "lost work cannot produce more replies"
    );
}

#[test]
#[ignore = "requires software Vulkan and synchronization validation"]
fn three_overlapping_plain_offscreen_frames_share_one_command_pool() {
    check_offscreen_pool(VulkanDevice::open(Capabilities::default(), true, true).unwrap());
}

#[test]
#[ignore = "requires software Vulkan and synchronization validation"]
#[should_panic(expected = "plain offscreen frames must share one command pool")]
fn seeded_one_command_pool_per_overlapping_plain_offscreen_frame() {
    check_offscreen_pool(
        PacedVulkanDevice::open_for(Capabilities::default(), true, true, None).unwrap(),
    );
}

fn check_offscreen_pool<M: Mode>(mut d: GraphicsQueue<M>) {
    let began = Instant::now();
    for group in 0..8 {
        d.cx.trace.borrow_mut().hold = true;
        let first = group * 3 + 1;
        for id in first..first + 3 {
            let frame = if id == 1 {
                setup_as(0, SIZE, 1, RGBA)
            } else {
                frame(draw(0, 1, id as u8))
            };
            d.submit(SubmissionId(id), &frame);
        }
        assert_eq!(d.flight.len(), 3);
        let pools = {
            let trace = d.cx.trace.borrow();
            assert_eq!(
                trace.command_pool_flags,
                [vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER],
                "plain offscreen frames must share one command pool with individual buffer reset"
            );
            trace.command_pool_flags.len()
        };
        d.cx.trace.borrow_mut().hold = false;
        let replies = output(&mut d);
        for id in first..first + 3 {
            committed(&replies, id);
        }
        if group == 0 || group == 7 {
            eprintln!(
                "{} offscreen frames, {pools} command pool, {:?}",
                first + 2,
                began.elapsed()
            );
        }
    }
    clean(d);
}

#[test]
#[ignore = "requires software Vulkan and synchronization validation"]
fn paced_command_pool_has_no_individual_reset_flag() {
    check_paced_command_pool(trace::Seed::None);
}

#[test]
#[ignore = "requires software Vulkan and synchronization validation"]
#[should_panic(expected = "paced command pool must request empty flags")]
fn seeded_paced_command_pool_with_individual_reset_is_refused() {
    check_paced_command_pool(trace::Seed::PacedPoolReset);
}

fn check_paced_command_pool(seed: trace::Seed) {
    let mut d = PacedVulkanDevice::open_for(Capabilities::default(), true, true, None).unwrap();
    d.cx.trace.borrow_mut().seed = seed;
    d.submit(SubmissionId(1), &setup_as(0, SIZE, 1, RGBA));
    committed(&output(&mut d), 1);
    assert_eq!(
        d.cx.trace.borrow().command_pool_flags,
        [vk::CommandPoolCreateFlags::empty()],
        "paced command pool must request empty flags"
    );
    clean(d);
}

#[test]
#[ignore = "requires software Vulkan and synchronization validation"]
fn command_buffer_and_pool_calls_are_counted_under_their_own_names() {
    check_pool_calls(crate::laps::Fault::None);
}

#[test]
#[ignore = "requires software Vulkan and synchronization validation"]
#[should_panic(expected = "paced recycling's native calls")]
fn seeded_uncounted_command_pool_reset_is_refused() {
    check_pool_calls(crate::laps::Fault::Uncounted(crate::laps::Call::ResetPool));
}

fn check_pool_calls(fault: crate::laps::Fault) {
    let plain = VulkanDevice::open(Capabilities::default(), true, true).unwrap();
    assert_eq!(
        pool_calls(plain, fault),
        [
            ("vkCreateCommandPool", 0),
            ("vkResetCommandPool", 0),
            ("vkResetCommandBuffer", 4),
            ("vkAllocateCommandBuffers", 1),
            ("vkBeginCommandBuffer", 5),
            ("vkFreeCommandBuffers", 1),
            ("vkDestroyCommandPool", 0),
        ],
        "a plain queue's native calls"
    );
    let paced = PacedVulkanDevice::open_for(Capabilities::default(), true, true, None).unwrap();
    assert_eq!(
        pool_calls(paced, fault),
        [
            ("vkCreateCommandPool", 1),
            ("vkResetCommandPool", 4),
            ("vkResetCommandBuffer", 0),
            ("vkAllocateCommandBuffers", 1),
            ("vkBeginCommandBuffer", 5),
            ("vkFreeCommandBuffers", 0),
            ("vkDestroyCommandPool", 1),
        ],
        "paced recycling's native calls"
    );
}

/// After a first five encoders fill the four a queue keeps, five more at once reuse those
/// four, make one, and release the one the queue does not keep.
fn pool_calls<M: Mode>(d: GraphicsQueue<M>, fault: crate::laps::Fault) -> Vec<(&'static str, u64)> {
    use crate::laps::Call;
    let five = || {
        let encoders: Vec<_> = (0..5)
            .map(|_| d.cx.begin::<M>(&d.command_pools).unwrap())
            .collect();
        drop(encoders);
    };
    five();
    d.cx.laps.fault.set(fault);
    d.cx.laps.start();
    five();
    let calls = d.cx.laps.stop().calls;
    let profile = d.profile();
    let kinds = [
        Call::CreatePool,
        Call::ResetPool,
        Call::ResetBuffer,
        Call::Allocate,
        Call::BeginBuffer,
        Call::Free,
        Call::DestroyPool,
    ];
    clean(d);
    kinds
        .map(|call| (call.name(&profile), calls[call as usize]))
        .to_vec()
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn fifth_present_reports_the_first_picture_and_the_tail_expires_once() {
    check_fifth_present(true, false);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
fn an_unread_present_time_answers_its_picture_not_reported() {
    check_fifth_present(true, true);
}

#[test]
#[ignore = "requires headless Vulkan and synchronization validation"]
#[should_panic(expected = "the fifth present must report the first picture")]
fn seeded_driver_delays_first_picture_past_the_fifth_present() {
    check_fifth_present(false, false);
}

fn check_fifth_present(on_fifth_present: bool, unread: bool) {
    let mut d = android();
    install_timing(&d, false);
    boundary(&d, |b| {
        let timing = b.timing.as_mut().unwrap();
        timing.report_on_fifth_present = on_fifth_present;
        timing.unread_times = unread;
    });
    Rc::new(ffi::Window::default())
        .attach_with(&mut d, ID, SIZE, RGBA, ())
        .unwrap();
    let mut ledger = BTreeMap::new();
    now(&d, 1);
    record(&mut ledger, first(&mut d, 1, 0, SIZE, &[0]));
    for id in 2..=5 {
        assert!(ledger.is_empty(), "reported before the fifth present");
        now(&d, id);
        record(&mut ledger, submit(&mut d, id));
    }
    let first = if unread {
        NotReported
    } else {
        Presented {
            at: crate::surface_boundary::TimingScript::actual(1),
        }
    };
    assert_eq!(
        ledger,
        BTreeMap::from([(1, first)]),
        "the fifth present must report the first picture"
    );
    assert_eq!(d.pending_timings(), 4);
    now(&d, 2_000_000_001);
    record(&mut ledger, d.poll());
    assert_eq!(ledger.len(), 1, "the tail has yet to reach expiry");
    for id in 2..=5 {
        now(&d, 2_000_000_000 + id);
        record(&mut ledger, d.poll());
        assert_eq!(ledger.len(), id as usize);
        assert_eq!(ledger[&id], NotReported);
    }
    assert_eq!(d.pending_timings(), 0);
    d.detach_surface(ID).unwrap();
    assert!(d.poll().is_empty());
    clean(d);
}
