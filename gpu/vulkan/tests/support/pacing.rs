use super::*;
use crate::monotonic_ns;
use exact_gpu_device::Reply;
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Script {
    now: u64,
    sink: Option<UpdateSink>,
    parks: Vec<Option<u64>>,
    on_park: Option<Box<dyn FnOnce()>>,
    resumes: usize,
    stops: usize,
    ends: usize,
    end_delay: Duration,
    close_after_probe: bool,
    refuse_end: bool,
    callbacks: usize,
    pending_start: bool,
    ready_after_probe: Option<Duration>,
}

#[derive(Clone, Default)]
pub(crate) struct Source(Rc<RefCell<Script>>);

impl UpdateSource for Source {
    fn now(&self) -> u64 {
        self.0.borrow().now
    }

    fn start(&mut self, sink: UpdateSink) -> Result<(), String> {
        self.0.borrow_mut().sink = Some(sink);
        Ok(())
    }

    fn ready(&mut self) -> Result<bool, String> {
        let mut script = self.0.borrow_mut();
        let ready = !script.pending_start;
        if let Some(delay) = script.ready_after_probe.take() {
            script.pending_start = false;
            thread::sleep(delay);
        }
        Ok(ready)
    }

    fn resume(&mut self) {
        self.0.borrow_mut().resumes += 1;
    }

    fn stop(&mut self) {
        self.0.borrow_mut().stops += 1;
    }

    fn end(&mut self, until: Instant) -> Result<bool, String> {
        let mut s = self.0.borrow_mut();
        let left = until.saturating_duration_since(Instant::now());
        if std::mem::take(&mut s.close_after_probe) {
            // Return the pending observation after the join becomes collectible.
            thread::sleep(left);
            return Ok(false);
        }
        thread::sleep(s.end_delay.min(left));
        let timed_out = s.end_delay > left;
        s.sink = None;
        s.ends += 1;
        if timed_out || std::mem::take(&mut s.refuse_end) {
            return Err("scripted shutdown timeout; fix: retry source shutdown".into());
        }
        Ok(true)
    }

    fn park(&mut self, duration: Option<Duration>) {
        let hook = {
            let mut s = self.0.borrow_mut();
            let nanos = duration.map(|d| d.as_nanos().try_into().unwrap());
            s.parks.push(nanos);
            s.now += nanos.unwrap_or(0);
            s.on_park.take()
        };
        if let Some(hook) = hook {
            hook();
        } else {
            assert!(duration.is_some(), "unbounded park without a scripted wake");
        }
    }
}

impl Source {
    #[cfg(feature = "surface-tests")]
    pub(crate) fn ends(&self) -> usize {
        self.0.borrow().ends
    }

    #[cfg(feature = "surface-tests")]
    pub(crate) fn delay_end(&self, delay: Duration) {
        self.0.borrow_mut().end_delay = delay;
    }

    pub(crate) fn sink(&self) -> UpdateSink {
        self.0.borrow().sink.clone().unwrap()
    }

    pub(crate) fn at(&self, now: u64) {
        self.0.borrow_mut().now = now;
    }

    pub(crate) fn offer(&self, at: u64, target: u64, period: u64) -> bool {
        self.at(at);
        let sink = self.sink();
        let Some(request) = sink.requested() else {
            return false;
        };
        self.0.borrow_mut().callbacks += 1;
        sink.publish(request, DisplayUpdate { at, target, period });
        true
    }

    fn dispatch_posted(&self, request: UpdateRequest, update: DisplayUpdate) {
        let mut script = self.0.borrow_mut();
        if let Some(sink) = script.sink.clone() {
            script.callbacks += 1;
            sink.publish(request, update);
        }
    }
}

type Pacer = VulkanFrameExecutor<Source>;

fn setup() -> (Pacer, Source, NoticeWake) {
    let source = Source::default();
    let executor = Pacer::with_source(source.clone(), Default::default(), false, None);
    let wake = NoticeWake::default();
    wake.bind();
    (executor, source, wake)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn platform_clock_uses_monotonic_nanoseconds() {
    let read = || {
        let time = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
        time.tv_sec as u64 * SECOND + time.tv_nsec as u64
    };
    let before = read();
    let now = monotonic_ns();
    assert!((before..=read()).contains(&now));
}

#[test]
fn wake_deadline_update_rest_precede_in_that_order() {
    check_precedence(Pacer::wait);
}

#[test]
#[should_panic(expected = "wake must beat a due deadline")]
fn seeded_deadline_before_wake_is_refused() {
    check_precedence(|executor, wake, deadline, bound| {
        if deadline.is_some_and(|at| executor.source.now() >= at) {
            Ok(Wait::Deadline)
        } else {
            executor.wait(wake, deadline, bound)
        }
    });
}

fn check_precedence(
    mut wait: impl FnMut(&mut Pacer, &NoticeWake, Option<u64>, u64) -> Result<Wait<()>, String>,
) {
    let (mut executor, source, wake) = setup();
    executor.updates(true).unwrap();
    assert!(source.offer(5, 15, 10));
    wake.signal();
    for _ in 0..2 {
        assert!(
            matches!(wait(&mut executor, &wake, Some(5), 0).unwrap(), Wait::Wake),
            "wake must beat a due deadline"
        );
    }
    let wake = wake.arm();
    assert!(matches!(
        wait(&mut executor, &wake, Some(5), 0).unwrap(),
        Wait::Deadline
    ));
    assert!(matches!(
        wait(&mut executor, &wake, None, 0).unwrap(),
        Wait::Update {
            target: 15,
            period: 10,
            kind: TargetKind::Display,
            ..
        }
    ));
    assert!(matches!(
        wait(&mut executor, &wake, None, 0).unwrap(),
        Wait::Rest
    ));
    assert!(source.0.borrow().parks.is_empty());
}

#[test]
fn wake_between_check_and_park_is_latched_and_ends_the_real_park() {
    let (mut executor, source, wake) = setup();
    let checked = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let check = checked.clone();
    let signalled = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let worker_wake = wake.clone();
    let done = signalled.clone();
    let worker = thread::spawn(move || {
        let limit = Instant::now() + Duration::from_secs(2);
        while !check.load(std::sync::atomic::Ordering::Acquire) {
            assert!(Instant::now() < limit, "frame thread did not reach park");
            thread::yield_now();
        }
        worker_wake.signal();
        done.store(true, std::sync::atomic::Ordering::Release);
    });
    source.0.borrow_mut().on_park = Some(Box::new(move || {
        checked.store(true, std::sync::atomic::Ordering::Release);
        let limit = Instant::now() + Duration::from_secs(2);
        while !signalled.load(std::sync::atomic::Ordering::Acquire) {
            assert!(Instant::now() < limit, "worker did not signal");
            thread::yield_now();
        }
        thread::park_timeout(Duration::from_secs(2));
    }));
    let began = Instant::now();
    assert!(matches!(executor.wait(&wake, None, 0).unwrap(), Wait::Wake));
    assert!(began.elapsed() < Duration::from_secs(1));
    assert!(wake.interrupted());
    worker.join().unwrap();
}

#[test]
fn four_untaken_updates_stop_requests_and_a_take_restarts_them() {
    check_rest(|_| {}, |_| {});
}

#[test]
#[should_panic(expected = "a fifth callback was requested")]
fn seeded_rest_ignoring_the_four_callback_limit_is_refused() {
    check_rest(|_| {}, |sink| sink.0.lock().unwrap().untaken = 0);
}

#[test]
#[should_panic(expected = "a replacement update unparked the frame thread")]
fn seeded_replacement_unpark_is_refused() {
    check_rest(|sink| sink.0.lock().unwrap().unpark_display(), |_| {});
}

fn check_rest(after_replacement: impl Fn(&UpdateSink), before_fifth: impl FnOnce(&UpdateSink)) {
    let (mut executor, source, wake) = setup();
    executor.updates(true).unwrap();
    assert!(source.offer(1, 11, 1));
    let sink = source.sink();
    let unparks = sink.0.lock().unwrap().display_unparks;
    assert_eq!(unparks, 1);
    for at in 2..=4 {
        assert!(source.offer(at, 10 + at, 1));
        after_replacement(&sink);
        let unparks = sink.0.lock().unwrap().display_unparks;
        assert_eq!(unparks, 1, "a replacement update unparked the frame thread");
    }
    before_fifth(&sink);
    assert!(!source.offer(5, 15, 1), "a fifth callback was requested");
    assert_eq!(source.0.borrow().resumes, 1);
    assert!(matches!(
        executor.wait(&wake, None, 0).unwrap(),
        Wait::Update { target: 14, .. }
    ));
    assert_eq!(source.0.borrow().resumes, 2);
    assert!(source.offer(6, 16, 1));
}

#[test]
fn silence_restarts_on_enable_or_recent_display_activity() {
    let (mut executor, source, wake) = setup();
    source.at(100);
    executor.updates(true).unwrap();
    assert!(matches!(
        executor.wait(&wake, None, 40).unwrap(),
        Wait::Rest
    ));
    assert_eq!(source.0.borrow().parks, [Some(40)]);
    executor.updates(false).unwrap();
    source.at(180);
    executor.updates(true).unwrap();
    let sink = source.sink();
    let hook_source = source.clone();
    source.0.borrow_mut().on_park = Some(Box::new(move || {
        hook_source.at(219);
        let request = sink.requested().unwrap();
        sink.publish(
            request,
            DisplayUpdate {
                at: 219,
                target: 250,
                period: 8,
            },
        );
    }));
    assert!(matches!(
        executor.wait(&wake, None, 40).unwrap(),
        Wait::Update { target: 250, .. }
    ));
    source.at(230);
    assert!(matches!(
        executor.wait(&wake, None, 40).unwrap(),
        Wait::Rest
    ));
    assert_eq!(source.now(), 270);
}

#[test]
fn display_activity_without_an_update_prevents_premature_rest() {
    let (mut executor, source, wake) = setup();
    source.at(100);
    executor.updates(true).unwrap();
    let sink = source.sink();
    source.0.borrow_mut().on_park = Some(Box::new(move || {
        sink.observed(sink.requested().unwrap(), 139);
    }));
    assert!(matches!(
        executor.wait(&wake, None, 40).unwrap(),
        Wait::Rest
    ));
    assert_eq!(source.0.borrow().parks, [Some(40), Some(39)]);
    assert_eq!(source.now(), 179);
}

#[test]
fn expired_callbacks_count_toward_the_four_untaken_limit() {
    check_expired_callbacks(|_| {});
}

#[test]
#[should_panic(expected = "fifth expired callback requested")]
fn seeded_expired_callbacks_ignoring_the_stop_limit_are_refused() {
    check_expired_callbacks(|sink| sink.0.lock().unwrap().untaken = 0);
}

fn check_expired_callbacks(after_callback: impl Fn(&UpdateSink)) {
    let (mut executor, source, wake) = setup();
    executor.updates(true).unwrap();
    let sink = source.sink();
    for at in 1..=4 {
        let request = sink.requested().unwrap();
        sink.timeline(request, at, (1, 0), |_| 0, |_| 0);
        after_callback(&sink);
    }
    assert!(
        sink.requested().is_none(),
        "fifth expired callback requested"
    );
    assert!(matches!(executor.wait(&wake, None, 1).unwrap(), Wait::Rest));
}

#[test]
fn repeated_future_targets_count_toward_the_four_untaken_limit() {
    check_repeated_targets(|_| {}, |_| {});
}

#[test]
#[should_panic(expected = "a fifth callback with a repeated target was requested")]
fn seeded_repeated_targets_ignoring_the_stop_limit_are_refused() {
    check_repeated_targets(|sink| sink.0.lock().unwrap().untaken = 0, |_| {});
}

#[test]
#[should_panic(expected = "greatest pending target must remain available")]
fn seeded_regressing_callback_replaces_the_pending_target() {
    check_repeated_targets(
        |_| {},
        |sink| {
            sink.0.lock().unwrap().pending.as_mut().unwrap().target = 120;
        },
    );
}

fn check_repeated_targets(after_callback: impl Fn(&UpdateSink), regress: impl FnOnce(&UpdateSink)) {
    let (mut executor, source, wake) = setup();
    executor.updates(true).unwrap();
    assert!(source.offer(1, 100, 10));
    assert!(matches!(
        executor.wait(&wake, None, 0).unwrap(),
        Wait::Update { target: 100, .. }
    ));

    let sink = source.sink();
    assert!(source.offer(2, 130, 10));
    assert!(source.offer(3, 120, 10));
    regress(&sink);
    assert_eq!(sink.0.lock().unwrap().untaken, 2);
    source.at(125);
    assert!(
        matches!(
            executor.wait(&wake, None, 0).unwrap(),
            Wait::Update { target: 130, .. }
        ),
        "greatest pending target must remain available"
    );

    for at in 126..=129 {
        assert!(source.offer(at, 130, 10));
        let pending = sink.0.lock().unwrap().pending;
        assert!(pending.is_none());
        after_callback(&sink);
    }
    assert!(
        sink.requested().is_none(),
        "a fifth callback with a repeated target was requested"
    );

    assert!(matches!(executor.wait(&wake, None, 0).unwrap(), Wait::Rest));
    assert!(source.offer(130, 140, 10));
    assert!(source.offer(131, 130, 10));
    assert!(matches!(
        executor.wait(&wake, None, 0).unwrap(),
        Wait::Update { target: 140, .. }
    ));
}

#[test]
fn first_callback_with_one_usable_timeline_updates_and_records_activity() {
    check_first_timeline(false, false);
}

#[test]
#[should_panic(expected = "first callback must count as display activity")]
fn seeded_first_callback_without_a_period_is_dropped() {
    check_first_timeline(true, false);
}

#[test]
#[should_panic(expected = "initial period must be unknown")]
fn seeded_first_callback_invents_a_nanosecond_period() {
    check_first_timeline(false, true);
}

fn check_first_timeline(drop_first: bool, invent_period: bool) {
    let (mut executor, source, wake) = setup();
    source.at(100);
    executor.updates(true).unwrap();
    let sink = source.sink();
    let request = sink.requested().unwrap();
    if !drop_first {
        sink.timeline(request, 110, (1, 0), |_| 115, |_| 120);
    }
    let last_display = sink.0.lock().unwrap().last_display;
    assert_eq!(
        last_display, 110,
        "first callback must count as display activity"
    );
    if invent_period {
        sink.0.lock().unwrap().pending.as_mut().unwrap().period = 1;
    }
    source.at(110);
    assert!(
        matches!(
            executor.wait(&wake, None, 0).unwrap(),
            Wait::Update {
                target: 120,
                period: 0,
                ..
            }
        ),
        "initial period must be unknown"
    );
    source.at(120);
    sink.timeline(request, 120, (1, 0), |_| 125, |_| 130);
    assert!(matches!(
        executor.wait(&wake, None, 0).unwrap(),
        Wait::Update {
            target: 130,
            period: 10,
            ..
        }
    ));
}

#[test]
fn disable_drops_the_update_and_invalidates_an_already_posted_callback() {
    check_disable(|executor| executor.updates(false).unwrap());
}

#[test]
#[should_panic(expected = "callback requested while disabled")]
fn seeded_source_ignoring_disable_is_refused() {
    check_disable(|_| {});
}

#[test]
#[should_panic(expected = "worker dispatched after disable")]
fn seeded_disable_without_joining_the_worker_is_refused() {
    check_disable(|executor| executor.sink.0.lock().unwrap().retire());
}

fn check_disable(disable: impl FnOnce(&mut Pacer)) {
    let (mut executor, source, wake) = setup();
    executor.updates(true).unwrap();
    assert!(source.offer(5, 15, 10));
    let sink = source.sink();
    let old = sink.requested().unwrap();
    disable(&mut executor);
    assert!(
        sink.requested().is_none(),
        "callback requested while disabled"
    );
    // A worker still present would dispatch the callback already posted before disable.
    let late = DisplayUpdate {
        at: 10,
        target: 20,
        period: 10,
    };
    let before = source.0.borrow().callbacks;
    source.dispatch_posted(old, late);
    assert_eq!(
        source.0.borrow().callbacks,
        before,
        "worker dispatched after disable"
    );
    assert_eq!(source.0.borrow().ends, 1);
    thread::park_timeout(Duration::ZERO);
    sink.publish(old, late);
    let began = Instant::now();
    thread::park_timeout(Duration::from_millis(8));
    assert!(began.elapsed() >= Duration::from_millis(4));
    assert!(matches!(
        executor.wait(&wake, Some(20), 0).unwrap(),
        Wait::Deadline
    ));
    executor.updates(true).unwrap();
    sink.publish(
        old,
        DisplayUpdate {
            at: 25,
            target: 35,
            period: 10,
        },
    );
    assert!(matches!(executor.wait(&wake, None, 0).unwrap(), Wait::Rest));
}

pub(crate) fn idle_executor_polls_while_warming_and_delivers_worker_loss() {
    use ash::vk;
    use std::sync::mpsc;

    for lost in [false, true] {
        let (mut executor, source, wake) = setup();
        let mut device = executor.recover(None, 1).unwrap();
        if lost {
            device.cx.deal_warming(2, vk::Result::ERROR_DEVICE_LOST);
        }
        let warm = device
            .launch
            .kit
            .as_ref()
            .unwrap()
            .task(&device.cx.compiler());
        let (started, running) = mpsc::sync_channel(0);
        let (release, released) = mpsc::channel();
        let mut task = Some(Box::new(move || {
            started.send(()).unwrap();
            if released.recv().is_ok() {
                warm();
            }
        }) as crate::kept::Task);
        device.launch.kept.grow(1, || task.take(), || Ok(()));
        running.recv_timeout(Duration::from_secs(2)).unwrap();

        assert!(device.flight.is_empty() && device.replies.is_empty());
        let due = executor.poll_by(&device);
        assert_eq!(due, Some(1_000_000), "idle warming must schedule a poll");
        assert!(matches!(
            executor.wait(&wake, due, 0).unwrap(),
            Wait::Deadline
        ));
        assert!(device.poll().is_empty());
        if !lost {
            assert_eq!(executor.poll_by(&device), Some(2_000_000));
        }
        release.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while device.launch.kept.warming() {
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
        if lost {
            assert!(device.cx.warming_lost());
            assert!(device.replies.is_empty());
            assert_eq!(
                executor.poll_by(&device),
                Some(source.now() + POLL_INTERVAL),
                "loss published after poll must schedule a future poll"
            );
        }
        let replies = device.poll();
        if lost {
            assert!(matches!(
                &replies[..],
                [Reply {
                    generation: 1,
                    body: exact_gpu_device::ReplyBody::DeviceLost { generation: 1 },
                    ..
                }]
            ));
        } else {
            assert!(replies.is_empty());
        }
        assert!(executor.poll_by(&device).is_none());
        assert!(device.poll().is_empty());
        assert_eq!(source.now(), 1_000_000);
    }
}

pub(crate) fn recovery_delivers_warming_loss_discovered_while_joining() {
    use crate::{ReplyBody, vk};
    use std::sync::mpsc;

    for lost in [false, true] {
        let (mut executor, _, _) = setup();
        let mut device = executor.recover(None, 1).unwrap();
        if lost {
            device.cx.deal_warming(2, vk::Result::ERROR_DEVICE_LOST);
        }
        let warm = device
            .launch
            .kit
            .as_ref()
            .unwrap()
            .task(&device.cx.compiler());
        let closing = device.launch.kept.wait_for_closure();
        let (entered, running) = mpsc::channel();
        let mut task = Some(Box::new(move || {
            entered.send(()).unwrap();
            closing();
            warm();
        }) as crate::kept::Task);
        device.launch.kept.grow(1, || task.take(), || Ok(()));
        running.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(device.flight.is_empty() && device.surfaces.is_empty());
        let mut next = executor.recover(Some(device), 2).unwrap();
        let replies = next.poll();
        if lost {
            assert_eq!(
                replies,
                [Reply {
                    generation: 1,
                    submission: SubmissionId(0),
                    body: ReplyBody::DeviceLost { generation: 1 },
                }]
            );
        } else {
            assert!(replies.is_empty(), "{replies:?}");
        }
        assert_eq!(next.generation(), 2);
        assert!(next.poll().is_empty());
    }
}

#[test]
fn a_terminal_worker_exit_is_read_once_and_restarted() {
    for enable_first in [false, true] {
        let (mut executor, source, wake) = setup();
        executor.updates(true).unwrap();
        let old = source.sink();
        let stale = old.requested().unwrap();
        assert!(worker::poll_continues(-1, &old));
        assert!(!worker::poll_continues(-4, &old));
        assert!(
            executor
                .updates(true)
                .unwrap_err()
                .contains("ALooper_pollOnce failed")
        );

        assert!(
            old.requested().is_none(),
            "dead worker still accepts callbacks"
        );
        if enable_first {
            executor.updates(true).unwrap();
        }
        let next = source.clone();
        source.0.borrow_mut().on_park = Some(Box::new(move || {
            old.publish(
                stale,
                DisplayUpdate {
                    at: 1,
                    target: 20,
                    period: 10,
                },
            );
            assert!(
                next.sink().0.lock().unwrap().pending.is_none(),
                "an old callback reached the restarted source"
            );
            assert!(next.offer(1, 10, 8), "source was not restarted");
        }));
        assert!(matches!(
            executor.wait(&wake, None, 2).unwrap(),
            Wait::Update { target: 10, .. }
        ));
        assert_eq!(source.0.borrow().ends, 1);
    }
}

pub(crate) fn executor_recovery_delivers_an_unread_source_fault_once() {
    let (mut executor, source, _) = setup();
    let first = executor.recover(None, 1).unwrap();
    executor.updates(true).unwrap();
    let reason = "scripted callback fault; fix: retry the display";
    source.sink().fail(reason.into());
    let second = executor.recover(Some(first), 2).unwrap();
    assert_eq!(second.generation(), 2);
    assert_eq!(executor.updates(false).unwrap_err(), reason);
    executor.updates(false).unwrap();
}

#[test]
fn a_fault_is_delivered_once_to_whichever_call_is_next() {
    for wait_first in [false, true] {
        let (mut executor, source, wake) = setup();
        executor.updates(true).unwrap();
        source
            .sink()
            .fail("scripted callback fault; fix: retry the display".into());
        let next = if wait_first {
            executor.wait(&wake, None, 0).unwrap_err()
        } else {
            executor.updates(false).unwrap_err()
        };
        assert_eq!(next, "scripted callback fault; fix: retry the display");
        assert!(
            source.sink().requested().is_some(),
            "refused state change stuck"
        );
        executor.updates(false).unwrap();
        assert!(matches!(
            executor.wait(&wake, Some(0), 0).unwrap(),
            Wait::Deadline
        ));
    }
}

#[test]
fn callback_work_and_rate_stay_bounded_at_two_sizes() {
    check_callback_work(false);
}

#[test]
#[should_panic(expected = "more than one native post per display callback")]
fn seeded_duplicate_native_post_is_refused() {
    check_callback_work(true);
}

fn check_callback_work(forget_pending_post: bool) {
    for (frames, cap) in [
        (120_u64, None),
        (960, None),
        (120, Some(30)),
        (960, Some(30)),
    ] {
        let (mut executor, source, wake) = setup();
        if let Some(cap) = cap {
            executor.set_rate_cap(NonZeroU32::new(cap).unwrap());
        }
        executor.updates(true).unwrap();
        let sink = source.sink();
        let mut taken = 0;
        let mut posts = 0;
        let mut pending = None;
        let began = Instant::now();
        for n in 0..frames {
            let target = 20_000_000 + n * 8_333_334;
            let at = target - 3_000_000;
            source.at(at);
            let before = posts;
            sink.post_callback(&mut pending, || posts += 1);
            if forget_pending_post {
                pending = None;
            }
            // The looper can wake again before it delivers the posted callback.
            sink.post_callback(&mut pending, || posts += 1);
            assert_eq!(
                posts - before,
                1,
                "more than one native post per display callback"
            );
            sink.publish(
                pending.take().unwrap(),
                DisplayUpdate {
                    at,
                    target,
                    period: 8_333_334,
                },
            );
            match executor.wait(&wake, None, 0).unwrap() {
                Wait::Update {
                    target: got,
                    period,
                    ..
                } => {
                    assert_eq!(got, target);
                    assert_eq!(period, 8_333_334);
                    taken += 1;
                }
                Wait::Rest => {}
                other => panic!("unexpected callback result {other:?}"),
            }
        }
        let s = source.0.borrow();
        assert_eq!(posts, frames);
        assert_eq!(taken, if cap.is_some() { frames / 4 } else { frames });
        assert!(s.parks.is_empty());
        assert_eq!(s.resumes, 1);
        eprintln!(
            "{frames} native posts, {taken} updates taken, cap {cap:?}, {} parks, {:?}",
            s.parks.len(),
            began.elapsed()
        );
    }
}

#[test]
fn rate_carries_fractional_phase_and_accepts_both_120_hz_roundings() {
    for (period, stride) in [(8_333_333, 2), (8_333_334, 2), (10_000_000, 0)] {
        let (mut executor, source, wake) = setup();
        executor.set_rate_cap(NonZeroU32::new(60).unwrap());
        executor.updates(true).unwrap();
        let mut updates = 0;
        for callback in 0..960 {
            let target = (callback + 1) * period;
            assert!(source.offer(target - 1, target, period));
            let update = executor.wait(&wake, None, 0).unwrap();
            let expected = if stride != 0 {
                callback % stride == 0
            } else {
                // At 100 Hz, 60 slots fall on callback indices 0, 2, 4, 5, 7, 9, ...
                callback % 5 == 0 || callback % 5 == 2 || callback % 5 == 4
            };
            if expected {
                assert!(
                    matches!(update, Wait::Update { target: got, period: got_period, .. }
                    if got == target && got_period == period),
                    "{period} ns callback {callback}: {update:?}"
                );
                updates += 1;
            } else {
                assert!(
                    matches!(update, Wait::Rest),
                    "{period} ns callback {callback}: {update:?}"
                );
            }
        }
        assert_eq!(updates, if stride == 2 { 480 } else { 576 });
    }
}

pub(crate) fn detached_offscreen_rate_request_preserves_the_attached_surfaces_cap() {
    let (mut executor, _, _) = setup();
    let mut device = executor.recover(None, 1).unwrap();
    let (a, b) = (SurfaceId(0), SurfaceId(1));
    let size = exact_gpu_device::Size {
        width: 1,
        height: 1,
    };
    device.offscreen_target(a, size).unwrap();
    device.offscreen_target(b, size).unwrap();
    let cap = NonZeroU32::new(60).unwrap();
    executor.rate(&mut device, a, cap).unwrap();
    device.detach_surface(b).unwrap();

    let refused = executor.rate(&mut device, b, NonZeroU32::new(30).unwrap());
    assert_eq!(executor.sink.0.lock().unwrap().rate, Some(cap));
    assert_eq!(
        refused.unwrap_err(),
        "unknown Vulkan surface 1; fix: attach it first"
    );
}

#[test]
fn an_elapsed_pending_target_restarts_a_stopped_source_and_waits_again() {
    let (mut executor, source, wake) = setup();
    executor.updates(true).unwrap();
    for at in 1..=4 {
        assert!(source.offer(at, at + 10, 10));
    }
    assert!(source.sink().requested().is_none());
    source.at(14);
    let next = source.clone();
    source.0.borrow_mut().on_park = Some(Box::new(move || {
        assert_eq!(next.0.borrow().resumes, 2, "stopped source must be rearmed");
        assert!(next.offer(20, 40, 10));
    }));
    assert!(
        matches!(
            executor.wait(&wake, None, 50).unwrap(),
            Wait::Update {
                target: 40,
                period: 10,
                ..
            }
        ),
        "wait returned an already elapsed target"
    );
    assert_eq!(source.0.borrow().parks, [Some(50)]);
}

#[test]
fn callback_period_survives_pause_and_coalescing() {
    let (mut executor, source, wake) = setup();
    executor.updates(true).unwrap();
    assert!(source.offer(0, 10, 8));
    assert!(matches!(
        executor.wait(&wake, None, 0).unwrap(),
        Wait::Update { period: 8, .. }
    ));
    executor.updates(false).unwrap();
    source.at(5 * SECOND);
    executor.updates(true).unwrap();
    assert!(source.offer(5 * SECOND, 5 * SECOND + 10, 8));
    assert!(source.offer(5 * SECOND + 8, 5 * SECOND + 18, 8));
    assert!(
        matches!(
            executor.wait(&wake, None, 0).unwrap(),
            Wait::Update { target, period: 8, .. } if target == 5 * SECOND + 18
        ),
        "wait must keep the callback period"
    );
}

pub(crate) fn recovery_ends_the_old_source_and_names_a_generation_mismatch() {
    let (mut executor, source, wake) = setup();
    let first = executor.recover(None, 1).unwrap();
    executor.updates(true).unwrap();
    let old = source.sink();
    assert!(old.requested().is_some());
    let refused = executor.recover(Some(first), 3).err().unwrap();
    assert!(
        refused.contains("generation 1 cannot serve generation 3"),
        "{refused}"
    );
    assert!(refused.contains("fix: "), "{refused}");
    assert!(old.requested().is_none());
    assert!(source.0.borrow().sink.is_none());
    assert_eq!(source.0.borrow().ends, 1);

    let second = executor.recover(None, 2).unwrap();
    assert_eq!(second.generation(), 2);
    assert!(second.surfaces.is_empty());
    wake.signal();
    assert!(matches!(executor.wait(&wake, None, 0).unwrap(), Wait::Wake));
    assert!(
        source.0.borrow().sink.is_none(),
        "preposted wake started the source"
    );
    let wake = wake.arm();
    assert!(matches!(
        executor.wait(&wake, Some(0), 0).unwrap(),
        Wait::Deadline
    ));
    assert!(
        source.0.borrow().sink.is_none(),
        "due deadline started the source"
    );
    assert!(matches!(executor.wait(&wake, None, 0).unwrap(), Wait::Rest));
    assert!(source.sink().requested().is_some());
    assert!(old.requested().is_none());
    let third = executor.recover(Some(second), 3).unwrap();
    assert_eq!(third.generation(), 3);
    assert!(third.surfaces.is_empty());
}

#[test]
fn resumed_native_timeline_uses_the_display_interval() {
    check_resumed_timeline(false);
}

#[test]
fn a_published_update_can_carry_an_unknown_period() {
    let (mut executor, source, wake) = setup();
    executor.updates(true).unwrap();
    assert!(source.offer(5, 15, 0));
    assert!(matches!(
        executor.wait(&wake, None, 0).unwrap(),
        Wait::Update {
            target: 15,
            period: 0,
            ..
        }
    ));
}

#[test]
fn restarting_the_worker_preserves_the_measured_period() {
    check_timeline_after_restart(|_, _| {});
}

#[test]
#[should_panic(expected = "first callback after restart must preserve the measured period")]
fn seeded_restart_with_an_empty_timing_history_is_refused() {
    check_timeline_after_restart(|sink, _| {
        sink.0.lock().unwrap().timeline = TimelineHistory::default();
    });
}

#[test]
#[should_panic(expected = "first callback after restart must preserve the measured period")]
fn seeded_restart_reusing_the_previous_target_is_refused() {
    check_timeline_after_restart(|sink, target| {
        sink.0.lock().unwrap().timeline.previous = Some(target);
    });
}

fn check_timeline_after_restart(seed: impl FnOnce(&UpdateSink, u64)) {
    let (mut executor, source, wake) = setup();
    let interval = 16_666_667;
    executor.updates(true).unwrap();
    let sink = source.sink();
    let old = sink.requested().unwrap();
    for (at, expected) in [(0, 0), (interval, interval)] {
        source.at(at);
        sink.timeline(
            old,
            at,
            (1, 0),
            |_| (at + 1) as i64,
            |_| (at + interval) as i64,
        );
        assert!(matches!(
            executor.wait(&wake, None, 0).unwrap(),
            Wait::Update { period, .. } if period == expected
        ));
    }

    executor.updates(false).unwrap();
    source.at(5 * SECOND);
    executor.updates(true).unwrap();
    assert_eq!(source.0.borrow().ends, 1);
    let sink = source.sink();
    let at = source.now();
    let request = sink.requested().unwrap();
    assert!(old != request);
    sink.timeline(
        old,
        at,
        (1, 0),
        |_| (at + 1) as i64,
        |_| (at + interval / 2) as i64,
    );
    seed(&sink, 2 * interval);
    sink.timeline(
        request,
        at,
        (1, 0),
        |_| (at + 1) as i64,
        |_| (at + interval) as i64,
    );
    assert!(
        matches!(
            executor.wait(&wake, None, 0).unwrap(),
            Wait::Update { target, period, .. } if target == at + interval && period == interval
        ),
        "first callback after restart must preserve the measured period"
    );
}

#[test]
fn an_unusable_callback_breaks_the_timeline_baseline() {
    let (mut executor, source, wake) = setup();
    executor.updates(true).unwrap();
    let sink = source.sink();
    let request = sink.requested().unwrap();
    let period = 16_666_667;
    for (index, usable) in [true, true, false, true].into_iter().enumerate() {
        let at = index as u64 * period;
        source.at(at);
        sink.timeline(
            request,
            at,
            (1, 0),
            |_| (at + u64::from(usable)) as i64,
            |_| (at + period) as i64,
        );
        if usable {
            let expected = if index == 0 { 0 } else { period };
            assert!(
                matches!(
                    executor.wait(&wake, None, period).unwrap(),
                    Wait::Update { period, .. } if period == expected
                ),
                "callback {index} must report its last measured display period"
            );
        }
    }
}

#[test]
fn a_regressing_native_target_preserves_the_pending_period() {
    check_regressing_native_target(false);
}

#[test]
#[should_panic(expected = "regressing callback changed the display period")]
fn seeded_regressing_native_target_becomes_the_period_baseline() {
    check_regressing_native_target(true);
}

fn check_regressing_native_target(seed: bool) {
    let (mut executor, source, wake) = setup();
    executor.updates(true).unwrap();
    let sink = source.sink();
    let request = sink.requested().unwrap();
    for (at, target) in [(100, 130), (101, 120), (102, 140)] {
        source.at(at);
        sink.timeline(request, at, (1, 0), |_| 110, |_| target);
        if seed && target == 120 {
            sink.0.lock().unwrap().timeline.previous = Some(120);
        }
    }
    assert_eq!(sink.0.lock().unwrap().untaken, 3);
    let update = executor.wait(&wake, None, 10).unwrap();
    assert!(
        matches!(
            update,
            Wait::Update {
                target: 140,
                period: 10,
                ..
            }
        ),
        "regressing callback changed the display period: {update:?}"
    );
}

#[test]
fn a_rate_capped_native_target_updates_the_display_period_baseline() {
    let (mut executor, source, wake) = setup();
    executor.set_rate_cap(NonZeroU32::new(30).unwrap());
    executor.updates(true).unwrap();
    let sink = source.sink();
    let request = sink.requested().unwrap();
    let interval = 16_666_667u64;
    for (index, take) in [(1, true), (2, false), (3, true)] {
        let at = (index - 1) * interval;
        source.at(at);
        sink.timeline(
            request,
            at,
            (1, 0),
            |_| at as i64 + 1,
            |_| (at + interval) as i64,
        );
        if take {
            let expected = if index == 1 { 0 } else { interval };
            assert!(matches!(
                executor.wait(&wake, None, interval).unwrap(),
                Wait::Update { period, .. } if period == expected
            ));
        } else {
            assert!(sink.0.lock().unwrap().pending.is_none());
        }
    }
}

#[test]
#[ignore = "requires a Vulkan driver"]
fn recovery_refuses_a_retired_generation_after_the_device_has_dropped() {
    check_retired_generation(false);
}

#[test]
#[ignore = "requires a Vulkan driver"]
#[should_panic(expected = "retired generation was reused")]
fn seeded_recovery_forgets_a_retired_generation() {
    check_retired_generation(true);
}

fn check_retired_generation(seed: bool) {
    let (mut executor, _, _) = setup();
    let first = executor.recover(None, 1).unwrap();
    drop(first);
    if seed {
        executor.generation = 0;
    }
    let error = executor
        .recover(None, 1)
        .err()
        .expect("retired generation was reused");
    assert!(error.contains("generation 1 cannot serve generation 1"));
    assert_eq!(executor.recover(None, 2).unwrap().generation(), 2);
}

#[test]
fn a_ready_replacement_survives_a_late_wait_after_a_caller_deadline() {
    let source = Source::default();
    let mut executor =
        VulkanFrameExecutor::with_source(source.clone(), Default::default(), false, None);
    executor.updates(true).unwrap();
    let wake = NoticeWake::default();
    wake.bind();
    source.sink().exited("worker lost".into());
    assert_eq!(executor.wait(&wake, None, 0).unwrap_err(), "worker lost");

    source.0.borrow_mut().pending_start = true;
    let due = source.now() + 1_000;
    assert!(matches!(
        executor.wait(&wake, Some(due), 0).unwrap(),
        Wait::Deadline
    ));
    assert!(matches!(executor.source_state, SourceState::Starting(_)));
    source.0.borrow_mut().pending_start = false;
    executor.source_state = SourceState::Starting(Instant::now());

    assert!(matches!(
        executor
            .wait(&wake, None, 0)
            .expect("ready replacement must survive a late wait"),
        Wait::Rest
    ));
    assert_eq!(source.0.borrow().resumes, 2);
}

#[test]
fn a_worker_that_becomes_ready_after_the_initial_probe_survives_the_startup_bound() {
    let (mut executor, source, wake) = setup();
    executor.updates(true).unwrap();
    source.sink().exited("worker lost".into());
    assert_eq!(executor.wait(&wake, None, 0).unwrap_err(), "worker lost");
    {
        let mut script = source.0.borrow_mut();
        script.pending_start = true;
        script.ready_after_probe = Some(crate::present::BOUND);
    }

    assert!(matches!(executor.wait(&wake, None, 0).unwrap(), Wait::Rest));
    assert!(executor.source_state == SourceState::Running);
    assert!(source.sink().requested().is_some());
    assert_eq!(source.0.borrow().resumes, 2);
    assert_eq!(
        source.0.borrow().stops,
        1,
        "only the lost worker is stopped"
    );
}

#[test]
fn a_worker_that_closes_after_the_initial_probe_allows_restart_past_the_shutdown_bound() {
    let (mut executor, source, _) = setup();
    executor.updates(true).unwrap();
    executor.retire_source();
    source.0.borrow_mut().close_after_probe = true;
    let deadline = Instant::now() + Duration::from_millis(1);

    assert_eq!(executor.advance_source(Some(deadline)).unwrap(), None);
    assert!(Instant::now() >= deadline);
    assert!(executor.source_state == SourceState::Running);
    assert!(source.sink().requested().is_some());
    let script = source.0.borrow();
    assert_eq!((script.stops, script.ends, script.resumes), (1, 1, 2));
}

#[test]
fn a_pending_replacement_gets_its_own_startup_deadline() {
    let (mut executor, source, _) = setup();
    executor.updates(true).unwrap();
    executor.retire_source();
    {
        let mut script = source.0.borrow_mut();
        script.close_after_probe = true;
        script.pending_start = true;
    }
    let retirement_deadline = Instant::now();

    let remaining = executor
        .advance_source(Some(retirement_deadline))
        .expect("retirement deadline must not time out the replacement");
    let SourceState::Starting(startup_deadline) = executor.source_state else {
        panic!("replacement must stay in Starting");
    };
    assert!(startup_deadline > retirement_deadline);
    assert!(remaining.is_some_and(|delay| !delay.is_zero()));
    assert!(source.sink().requested().is_none());
    {
        let mut script = source.0.borrow_mut();
        assert_eq!((script.stops, script.ends, script.resumes), (1, 1, 1));
        script.pending_start = false;
    }
    executor.updates(true).unwrap();
    assert!(executor.source_state == SourceState::Running);
    assert!(source.sink().requested().is_some());
}

#[test]
fn stop_invalidates_a_callback_while_timeline_getters_are_running() {
    use std::sync::mpsc;

    for (length, stalled_target) in [(2, None), (2, Some(0)), (16, Some(1))] {
        let source = Source::default();
        let mut executor =
            VulkanFrameExecutor::with_source(source.clone(), Default::default(), false, None);
        executor.updates(true).unwrap();
        let sink = source.sink();
        let request = sink.requested().unwrap();
        let (entered, running) = mpsc::channel();
        let (release, stalled) = mpsc::channel();
        let (stopped, stopping) = mpsc::channel();
        thread::scope(|scope| {
            let callback_sink = sink.clone();
            let callback = scope.spawn(move || {
                let hold = || {
                    entered.send(()).unwrap();
                    stalled.recv().unwrap();
                };
                callback_sink.timeline(
                    request,
                    10,
                    (length, 0),
                    |_| {
                        if stalled_target.is_none() {
                            hold();
                        }
                        20
                    },
                    |index| {
                        if stalled_target == Some(index) {
                            hold();
                        }
                        30 + index as i64
                    },
                );
            });
            let watchdog = scope.spawn(move || {
                let stopped_in_time = stopping.recv_timeout(Duration::from_secs(2)).is_ok();
                release.send(()).unwrap();
                stopped_in_time
            });
            running.recv_timeout(Duration::from_secs(2)).unwrap();
            executor.updates(false).unwrap();
            executor.updates(true).unwrap();
            stopped.send(()).ok();
            callback.join().unwrap();
            assert!(
                watchdog.join().unwrap(),
                "stop waited for a native timeline getter"
            );
        });
        let state = sink.0.lock().unwrap();
        assert!(state.requested() != Some(request));
        assert_eq!(
            (state.last_display, state.untaken, state.timeline.previous),
            (0, 0, None)
        );
        assert!(state.pending.is_none());
    }
}

#[test]
#[should_panic(expected = "resumed timeline must report a display interval")]
fn seeded_native_timeline_reusing_its_old_baseline_is_refused() {
    check_resumed_timeline(true);
}

fn check_resumed_timeline(reuse_old_baseline: bool) {
    let (mut executor, source, wake) = setup();
    executor.updates(true).unwrap();
    let sink = source.sink();
    let interval = 16_666_667;
    for at in (0..4).map(|tick| tick * interval) {
        let request = sink.requested().unwrap();
        sink.timeline(
            request,
            at,
            (2, 0),
            |_| at as i64 + 1,
            |i| (at + (i as u64 + 1) * interval) as i64,
        );
    }
    assert!(sink.requested().is_none());
    let resumed = 5 * SECOND;
    source.at(resumed);
    let next = source.clone();
    source.0.borrow_mut().on_park = Some(Box::new(move || {
        let request = sink.requested().unwrap();
        if reuse_old_baseline {
            sink.0.lock().unwrap().timeline.previous = Some(4 * interval);
        }
        sink.timeline(
            request,
            resumed,
            (1, 0),
            |_| resumed as i64 + 1,
            |_| (resumed + interval) as i64,
        );
        next.at(resumed);
    }));
    assert!(
        matches!(
            executor.wait(&wake, None, 10).unwrap(),
            Wait::Update { target, period, .. } if target == resumed + interval && period == interval
        ),
        "resumed timeline must report a display interval"
    );
}

#[test]
fn active_wait_rearms_a_source_exhausted_by_expired_timelines() {
    let (mut executor, source, wake) = setup();
    executor.updates(true).unwrap();
    let sink = source.sink();
    for at in 1..=4 {
        sink.timeline(sink.requested().unwrap(), at, (1, 0), |_| 0, |_| 0);
    }
    assert!(sink.requested().is_none());
    source.at(4);
    let callbacks = sink.clone();
    let stalled = source.clone();
    source.0.borrow_mut().on_park = Some(Box::new(move || {
        for at in 5..=8 {
            callbacks.timeline(callbacks.requested().unwrap(), at, (1, 0), |_| 0, |_| 0);
        }
        stalled.at(20);
    }));
    assert!(matches!(
        executor.wait(&wake, None, 10).unwrap(),
        Wait::Rest
    ));
    assert_eq!(source.now(), 30, "rest must be measured from the rearm");
    for at in 31..=34 {
        sink.timeline(sink.requested().unwrap(), at, (1, 0), |_| 0, |_| 0);
    }
    source.at(34);
    let next = source.clone();
    source.0.borrow_mut().on_park = Some(Box::new(move || {
        assert_eq!(
            next.0.borrow().resumes,
            4,
            "empty exhausted source must be rearmed"
        );
        sink.timeline(
            sink.requested().unwrap(),
            40,
            (2, 0),
            |_| 45,
            |i| 50 + i as i64 * 8,
        );
        next.at(40);
    }));
    assert!(matches!(
        executor.wait(&wake, None, 10).unwrap(),
        Wait::Update {
            target: 50,
            period: 8,
            ..
        }
    ));
}

#[test]
fn timed_out_disable_can_be_restarted_by_enable_or_wait() {
    for enable_first in [false, true] {
        let (mut executor, source, wake) = setup();
        executor.updates(true).unwrap();
        let old = source.sink();
        source.0.borrow_mut().refuse_end = true;
        assert!(
            executor
                .updates(false)
                .unwrap_err()
                .contains("shutdown timeout")
        );
        assert!(
            old.requested().is_none(),
            "retiring source accepts a callback"
        );
        if enable_first {
            executor.updates(true).unwrap();
        }
        let next = source.clone();
        source.0.borrow_mut().on_park = Some(Box::new(move || {
            assert!(next.offer(1, 10, 8), "source was not restarted");
        }));
        assert!(matches!(
            executor.wait(&wake, None, 2).unwrap(),
            Wait::Update { target: 10, .. }
        ));
        assert_eq!(source.0.borrow().ends, 2);
    }
}

#[path = "pacing_worker.rs"]
pub(crate) mod workers;

#[path = "pacing_regression.rs"]
mod regression;
