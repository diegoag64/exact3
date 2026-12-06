use super::*;
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::thread;

const TEST_WAIT: Duration = Duration::from_secs(2);

struct Owner(u32, Sender<u32>);

impl Drop for Owner {
    fn drop(&mut self) {
        let _ = self.1.send(self.0);
    }
}

pub(super) fn facts() -> RawViewFacts {
    RawViewFacts {
        width_px: 200,
        height_px: 100,
        density: 2.0,
        status: crate::Insets::default(),
        navigation: crate::Insets::default(),
        caption: crate::Insets::default(),
        cutout: crate::Insets::default(),
    }
}

pub(crate) fn reap_pending<W: Send + 'static, T: Send>(
    frame: &mut FrameHandle<W>,
    destroy: impl FnOnce() -> T + Send,
) -> T {
    let (wake, signalled) = channel();
    frame.register_wake(Arc::new(move || {
        let _ = wake.send(());
    }));
    while signalled.try_recv().is_ok() {}
    thread::scope(|scope| {
        let holder = scope.spawn(destroy);
        signalled.recv_timeout(TEST_WAIT).unwrap();
        let batch = frame.drain();
        assert!(batch.window.is_none() && batch.facts.is_none());
        holder.join().unwrap()
    })
}

#[test]
fn the_frame_reclaims_each_unattached_window_without_publishing_it() {
    let (main, mut stalled) = ShellCrossing::new().split();
    let (send, drops) = channel();
    for sequence in 0..64 {
        let id = main
            .open_window(Owner(sequence, send.clone()), facts(), 100, 100)
            .unwrap();
        assert_eq!(
            reap_pending(&mut stalled, || main.surface_destroyed(&id, 200)),
            WaitOutcome::Completed
        );
        assert_eq!(drops.try_recv().unwrap(), sequence);
        assert!(main.0.shared.state.load().windows.is_empty());
    }
    assert_eq!(main.window_timeouts(), 0);
    let (wake, signalled) = channel();
    stalled.register_wake(Arc::new(move || wake.send(()).unwrap()));
    assert!(signalled.try_recv().is_err(), "empty batch woke the frame");
    let batch = stalled.drain();
    assert!(batch.window.is_none());
    assert!(batch.facts.is_none());
}

#[test]
fn reclaiming_a_replacement_preserves_the_attached_windows_end_wake() {
    let (main, mut frame) = ShellCrossing::new().split();
    main.open_window(1, facts(), 100, 100).unwrap();
    let attached = frame.drain().window.unwrap();
    let replacement = main.open_window(2, facts(), 200, 200).unwrap();
    assert_eq!(
        reap_pending(&mut frame, || main.surface_destroyed(&replacement, 300)),
        WaitOutcome::Completed
    );

    let (wake, signalled) = channel();
    frame.register_wake(Arc::new(move || wake.send(()).unwrap()));
    assert_eq!(signalled.try_recv(), Ok(()));
    assert_eq!(attached.end_requested_at_ns(), Some(200));
    let batch = frame.drain();
    assert!(batch.window.is_none() && batch.facts.is_none());
}

fn q5(
    complete: impl Fn(Window<Owner>, &WindowEnd),
    end_new_first: bool,
) -> Result<(), &'static str> {
    let (main, mut frame) = ShellCrossing::with_bound(Duration::from_millis(100)).split();
    let (send, drops) = channel();
    let first = main
        .open_window(Owner(1, send.clone()), facts(), 100, 100)
        .unwrap();
    let old = frame.drain().window.unwrap();
    let (wake, signalled) = channel();
    frame.register_wake(Arc::new(move || wake.send(()).unwrap()));
    assert_eq!(main.surface_destroyed(&first, 200), WaitOutcome::TimedOut);
    signalled.recv_timeout(TEST_WAIT).unwrap();
    assert_eq!(main.window_timeouts(), 1);
    assert!(old.end_requested());
    let second = main.open_window(Owner(2, send), facts(), 100, 100).unwrap();
    signalled.recv_timeout(TEST_WAIT).unwrap();
    assert!(first < second);
    let new_end = second.end.clone();

    let assert_old_completion = |old| {
        complete(old, &new_end);
        assert_eq!(drops.try_recv().unwrap(), 1);
        if new_end.completed() {
            return Err("old completion acknowledged the newer window");
        }
        assert!(drops.try_recv().is_err());
        Ok(())
    };

    let (old, early_result) = if end_new_first {
        (Some(old), Ok(()))
    } else {
        (None, assert_old_completion(old))
    };
    early_result?;
    let new = frame.drain().window.unwrap();
    assert_eq!(new.id(), second);
    assert!(!new.end_requested());
    thread::scope(|scope| {
        let waiter = scope.spawn(|| main.surface_destroyed(&second, 200));
        signalled.recv_timeout(TEST_WAIT).unwrap();
        assert!(new.end_requested());
        let result = if let Some(old) = old {
            assert_old_completion(old)
        } else {
            Ok(())
        };
        drop(new);
        assert_eq!(waiter.join().unwrap(), WaitOutcome::Completed);
        assert_eq!(drops.try_recv().unwrap(), 2);
        result
    })
}

#[test]
fn timed_out_window_completes_only_its_own_end() {
    for end_new_first in [false, true] {
        q5(|old, _| drop(old), end_new_first).unwrap();
    }
}

#[test]
fn holder_times_out_while_another_thread_holds_stderr() {
    let (main, mut frame) = ShellCrossing::new().split();
    let id = main.open_window((), facts(), 100, 100).unwrap();
    let window = frame.drain().window.unwrap();
    let (locked, ready) = channel();
    let lock_holder = thread::spawn(move || {
        let _stderr = std::io::stderr().lock();
        locked.send(()).unwrap();
        thread::sleep(Duration::from_secs(2));
    });
    ready.recv_timeout(TEST_WAIT).unwrap();
    let started = Instant::now();
    let outcome = main.surface_destroyed(&id, 200);
    let elapsed = started.elapsed();
    lock_holder.join().unwrap();
    println!("stderr contention returned {outcome:?} in {elapsed:?}");
    assert_eq!(outcome, WaitOutcome::TimedOut);
    assert!(
        (WINDOW_WAIT_BOUND..WINDOW_WAIT_BOUND + Duration::from_millis(250)).contains(&elapsed),
        "stderr extended the holder wait to {elapsed:?}"
    );
    assert_eq!(main.surface_destroyed(&id, 300), WaitOutcome::TimedOut);
    assert_eq!(main.window_timeouts(), 1);
    drop(window);
    assert_eq!(main.surface_destroyed(&id, 400), WaitOutcome::Completed);
}

#[test]
fn holder_counts_the_first_timeout_while_the_frame_holds_the_queue() {
    let (main, mut frame) = ShellCrossing::with_bound(Duration::ZERO).split();
    let id = main.open_window((), facts(), 100, 100).unwrap();
    let owner = frame.drain().window.unwrap();
    let (published, wait_for_end) = channel();
    let (locked, wait_for_lock) = channel();
    let (unlock, hold_lock) = channel();
    let wait_for_lock = Mutex::new(wait_for_lock);
    frame.register_wake(Arc::new(move || {
        published.send(()).unwrap();
        wait_for_lock.lock().unwrap().recv().unwrap();
    }));
    let (returned, result) = channel();
    thread::scope(|scope| {
        let queue = &frame.0.state;
        scope.spawn(move || {
            wait_for_end.recv().unwrap();
            assert!(owner.end_requested());
            let guard = queue.load();
            locked.send(()).unwrap();
            hold_lock.recv().unwrap();
            drop(guard);
            drop(owner);
        });
        scope.spawn(|| {
            let outcome = main.surface_destroyed(&id, 200);
            returned.send((outcome, main.window_timeouts())).unwrap();
        });
        let while_locked = result.recv_timeout(Duration::from_millis(500));
        unlock.send(()).unwrap();
        assert_eq!(
            while_locked,
            Ok((WaitOutcome::TimedOut, 1)),
            "the timeout waited for the queue lock"
        );
    });
}

#[test]
fn seeded_completes_wrong_window() {
    let reason = q5(
        |old, newer| {
            drop(old);
            newer.complete();
        },
        true,
    )
    .unwrap_err();
    println!("{reason}");
    assert_eq!(reason, "old completion acknowledged the newer window");
}

mod queues;
mod release_order;

fn stalled_queue(
    attached: bool,
    destroy: impl FnOnce(&MainHandle<Owner>, &WindowId, &Mutex<()>) -> WaitOutcome + Send,
) -> Result<(), &'static str> {
    let (main, mut frame) = ShellCrossing::new().split();
    let (released, drops) = channel();
    let id = main
        .open_window(Owner(1, released), facts(), 100, 100)
        .unwrap();
    let owner = attached.then(|| frame.drain().window.unwrap());
    if attached {
        assert!(main.update_facts(
            &id,
            RawViewFacts {
                width_px: 201,
                ..facts()
            }
        ));
    }
    let (wake, signalled) = channel();
    frame.register_wake(Arc::new(move || wake.send(()).unwrap()));
    signalled.recv_timeout(TEST_WAIT).unwrap();
    let (locked, wait_for_lock) = channel();
    let (unlock, hold_lock) = channel();
    let (entering, entered) = channel();
    let (returned, result) = channel();
    let legacy = Mutex::new(());
    thread::scope(|scope| {
        let gate = &legacy;
        let end = id.end.clone();
        let consumer = scope.spawn(move || {
            let guard = gate.lock().unwrap();
            let snapshot = frame.0.state.load();
            locked.send(()).unwrap();
            hold_lock.recv().unwrap();
            let stamp = end.requested.load().as_deref().copied();
            drop(snapshot);
            drop(guard);
            (stamp, frame.drain(), owner)
        });
        wait_for_lock.recv_timeout(TEST_WAIT).unwrap();
        let holder = scope.spawn(|| {
            let started = Instant::now();
            entering.send(()).unwrap();
            let outcome = destroy(&main, &id, &legacy);
            returned.send((outcome, started.elapsed())).unwrap();
        });
        entered.recv_timeout(TEST_WAIT).unwrap();
        let deadline = WINDOW_WAIT_BOUND + Duration::from_millis(250);
        let while_locked = result.recv_timeout(deadline);
        let notified = signalled.try_recv();
        unlock.send(()).unwrap();
        holder.join().unwrap();
        let (stamp, batch, owner) = consumer.join().unwrap();
        let Ok((outcome, elapsed)) = while_locked else {
            return Err("the holder waited for the queue before reaching its deadline");
        };
        assert_eq!(outcome, WaitOutcome::TimedOut);
        assert!(
            (WINDOW_WAIT_BOUND..=deadline).contains(&elapsed),
            "{elapsed:?}"
        );
        assert_eq!(stamp, Some(200));
        assert_eq!(notified, Ok(()));
        assert!(batch.window.is_none() && batch.facts.is_none());
        drop(owner);
        assert_eq!(drops.try_recv(), Ok(1));
        assert_eq!(main.surface_destroyed(&id, 300), WaitOutcome::Completed);
        assert_eq!(main.window_timeouts(), 1);
        println!("queue locked before holder end, attached={attached}: {elapsed:?}");
        Ok(())
    })
}

#[test]
fn holder_publishes_end_and_times_out_with_the_queue_already_locked() {
    for attached in [true, false] {
        stalled_queue(attached, |main, id, _| main.surface_destroyed(id, 200)).unwrap();
    }
}

#[test]
fn seeded_queue_lock_before_holder_end_exceeds_the_deadline() {
    let refusal = stalled_queue(true, |main, id, legacy| {
        drop(legacy.lock().unwrap());
        main.surface_destroyed(id, 200)
    })
    .unwrap_err();
    assert_eq!(
        refusal,
        "the holder waited for the queue before reaching its deadline"
    );
    println!("{refusal}");
}

fn activity_while_drain_holds_snapshot(
    before_post: impl FnOnce(&Mutex<()>) + Send,
) -> Result<(), &'static str> {
    let (main, mut frame) = ShellCrossing::new().split();
    let id = main.open_window((), facts(), 100, 100).unwrap();
    assert!(main.lifecycle(Lifecycle::Resume, 101, 10));
    assert!(main.lifecycle(Lifecycle::WindowFocus(true), 102, 11));
    let window = frame.drain().window.unwrap();
    for at in 0..LIFECYCLE_CAPACITY - 2 {
        assert!(main.lifecycle(Lifecycle::TrimMemory(at as i32), at as u64, 0));
    }

    let (locked, holding) = channel();
    let (release, unlock) = channel();
    let (posted, posted_result) = channel();
    let (destroyed, outcome) = channel();
    let (finished, delivered) = channel();
    let legacy = Mutex::new(());
    thread::scope(|scope| {
        let gate = &legacy;
        let consumer = scope.spawn(move || {
            let batch = frame.drain_with(|| {
                let _guard = gate.lock().unwrap();
                locked.send(()).unwrap();
                unlock.recv().unwrap();
            });
            (frame, batch)
        });
        holding.recv_timeout(TEST_WAIT).unwrap();
        let holder_main = &main;
        scope.spawn(move || {
            before_post(gate);
            let touch = holder_main.input(Input::Pointer(crate::PointerSample {
                id: 0,
                phase: crate::Phase::Down,
                at_ns: 20,
                x_px: 4.0,
                y_px: 6.0,
                density: 1.0,
                primary: false,
            }));
            let inset = holder_main.update_facts(
                &id,
                RawViewFacts {
                    cutout: crate::Insets([1, 2, 3, 4]),
                    ..facts()
                },
            );
            let staged = holder_main.stage_window((), 201, 21);
            let pause = holder_main.lifecycle(Lifecycle::Pause, 300, 30);
            posted.send((touch, inset, staged, pause)).unwrap();
            destroyed
                .send(holder_main.surface_destroyed(&id, 200))
                .unwrap();
            let resume = holder_main.lifecycle(Lifecycle::Resume, 301, 31);
            let destroy = holder_main.lifecycle(Lifecycle::Destroy, 302, 32);
            finished.send((resume, destroy)).unwrap();
        });
        let result = posted_result.recv_timeout(Duration::from_millis(250));
        let holder = result.is_ok().then(|| outcome.recv_timeout(TEST_WAIT));
        let late_posts = holder.is_some().then(|| delivered.recv_timeout(TEST_WAIT));
        release.send(()).unwrap();
        let (mut frame, drained) = consumer.join().unwrap();
        let Ok((touch, inset, staged, pause)) = result else {
            return Err("Activity callbacks waited for drain");
        };
        assert!(touch && inset && pause);
        assert_eq!(holder, Some(Ok(WaitOutcome::TimedOut)));
        assert_eq!(late_posts, Some(Ok((false, true))));
        assert_eq!(
            main.surface_destroyed(&staged.unwrap(), 400),
            WaitOutcome::Completed
        );
        assert_eq!(window.end_requested_at_ns(), Some(200));
        let mut records = drained.lifecycle;
        let mut next = frame.drain();
        records.append(&mut next.lifecycle);
        assert_eq!(drained.lifecycle_overflow + next.lifecycle_overflow, 1);
        let mut inputs = drained.inputs;
        inputs.append(&mut next.inputs);
        assert_eq!(
            inputs,
            [
                Input::Pointer(crate::PointerSample {
                    id: 0,
                    phase: crate::Phase::Down,
                    at_ns: 20,
                    x_px: 4.0,
                    y_px: 6.0,
                    density: 2.0,
                    primary: false,
                }),
                Input::Focus {
                    focused: false,
                    at_ns: 30,
                    wall_ns: 300,
                },
            ]
        );
        let mut expected = (0..LIFECYCLE_CAPACITY - 2)
            .map(|at| StampedLifecycle {
                edge: Lifecycle::TrimMemory(at as i32),
                at_ns: at as u64,
                input_ns: 0,
            })
            .collect::<VecDeque<_>>();
        expected.extend([
            StampedLifecycle {
                edge: Lifecycle::Pause,
                at_ns: 300,
                input_ns: 30,
            },
            StampedLifecycle {
                edge: Lifecycle::Destroy,
                at_ns: 302,
                input_ns: 32,
            },
        ]);
        assert_eq!(records, expected);
        Ok(())
    })
}

#[test]
fn activity_posts_touch_insets_creation_and_pause_during_a_suspended_drain() {
    activity_while_drain_holds_snapshot(|_| {}).unwrap();
}

#[test]
fn seeded_activity_taking_the_drain_lock_blocks_callbacks() {
    let reason =
        activity_while_drain_holds_snapshot(|legacy| drop(legacy.lock().unwrap())).unwrap_err();
    assert_eq!(reason, "Activity callbacks waited for drain");
}

struct SlowOwner(Sender<thread::ThreadId>);

impl Drop for SlowOwner {
    fn drop(&mut self) {
        self.0.send(thread::current().id()).unwrap();
        thread::sleep(Duration::from_secs(2));
    }
}

fn slow_owner(
    destroy: impl FnOnce(&MainHandle<SlowOwner>, &WindowId) -> WaitOutcome,
) -> Result<(), &'static str> {
    let (main, mut frame) = ShellCrossing::new().split();
    let (dropping, started_drop) = channel();
    let (wake, signalled) = channel();
    frame.register_wake(Arc::new(move || wake.send(()).unwrap()));
    let id = main
        .open_window(SlowOwner(dropping), facts(), 100, 100)
        .unwrap();
    signalled.recv_timeout(TEST_WAIT).unwrap();

    let result = thread::scope(|scope| {
        let frame = scope.spawn(move || {
            signalled.recv_timeout(TEST_WAIT).ok();
            let batch = frame.drain();
            assert!(batch.window.is_none() && batch.facts.is_none());
            thread::current().id()
        });
        let started = Instant::now();
        let outcome = destroy(&main, &id);
        let elapsed = started.elapsed();
        let owner_thread = started_drop.recv_timeout(TEST_WAIT).unwrap();
        let dropping_on_frame_at_deadline = !frame.is_finished();
        let frame_thread = frame.join().unwrap();
        if owner_thread != frame_thread {
            return Err("unattached owner dropped on the holder");
        }
        assert_eq!(outcome, WaitOutcome::TimedOut);
        assert!(dropping_on_frame_at_deadline);
        assert!(
            (WINDOW_WAIT_BOUND..WINDOW_WAIT_BOUND + Duration::from_millis(250)).contains(&elapsed),
            "{elapsed:?}"
        );
        assert_eq!(main.window_timeouts(), 1);
        println!("slow owner returned {outcome:?} in {elapsed:?}");
        Ok(())
    });
    assert_eq!(main.surface_destroyed(&id, 300), WaitOutcome::Completed);
    result
}

#[test]
fn an_undrained_windows_slow_owner_drops_on_the_frame_after_the_holder_deadline() {
    slow_owner(|main, id| main.surface_destroyed(id, 200)).unwrap();
}

#[test]
fn seeded_inline_destruction_runs_the_slow_owner_on_the_holder() {
    let reason = slow_owner(|main, id| {
        id.end.request(200);
        let shared = &main.0.shared;
        let handoff = shared.update(|state| state.windows.drain());
        drop(handoff.take(shared));
        main.surface_destroyed(id, 200)
    })
    .unwrap_err();
    assert_eq!(reason, "unattached owner dropped on the holder");
}

fn suspended_completion(
    destroy: impl FnOnce(&MainHandle<()>, &WindowId, &Mutex<()>) -> WaitOutcome + Send,
) -> Result<(), &'static str> {
    let (main, mut frame) = ShellCrossing::new().split();
    let id = main.open_window((), facts(), 100, 100).unwrap();
    let window = frame.drain().window.unwrap();
    let legacy_completion = Mutex::new(());
    let (locked, holding) = channel();
    let (unlock, release) = channel();
    let (returned, result) = channel();
    thread::scope(|scope| {
        let completion_lock = &legacy_completion;
        scope.spawn(move || {
            let completion = completion_lock.lock().unwrap();
            let queue = frame.0.state.load();
            locked.send(()).unwrap();
            release.recv().unwrap();
            drop(queue);
            drop(window);
            drop(completion);
        });
        holding.recv_timeout(TEST_WAIT).unwrap();
        scope.spawn(|| {
            let started = Instant::now();
            let outcome = destroy(&main, &id, &legacy_completion);
            returned.send((outcome, started.elapsed())).unwrap();
        });
        let bound = WINDOW_WAIT_BOUND + Duration::from_millis(250);
        let before_release = result.recv_timeout(bound);
        unlock.send(()).unwrap();
        let Ok((outcome, elapsed)) = before_release else {
            return Err("holder waited for the suspended frame completion");
        };
        assert_eq!(outcome, WaitOutcome::TimedOut);
        assert!(
            (WINDOW_WAIT_BOUND..=bound).contains(&elapsed),
            "{elapsed:?}"
        );
        assert_eq!(main.window_timeouts(), 1);
        println!("suspended completion returned {outcome:?} in {elapsed:?}");
        Ok(())
    })
}

#[test]
fn frame_completion_cannot_hold_the_holder_past_its_deadline() {
    suspended_completion(|main, id, _| main.surface_destroyed(id, 200)).unwrap();
}

#[test]
fn seeded_holder_completion_lock_waits_for_the_suspended_frame() {
    let refusal = suspended_completion(|main, id, completion| {
        let _guard = completion.lock().unwrap();
        main.surface_destroyed(id, 200)
    })
    .unwrap_err();
    assert_eq!(refusal, "holder waited for the suspended frame completion");
}

fn lifecycle_work(
    count: usize,
    before_drain: impl FnOnce(&Shared<()>),
) -> Result<(), (usize, usize)> {
    let (main, mut frame) = ShellCrossing::new().split();
    let shared = &main.0.shared;
    let start = Instant::now();
    for at in 0..count {
        assert!(main.lifecycle(Lifecycle::TrimMemory(at as i32), at as u64, 0));
    }
    let post_elapsed = start.elapsed();
    let start = Instant::now();
    before_drain(shared);
    let batch = frame.drain();
    let visits = shared.lifecycle_visits.load(Ordering::Relaxed);
    let drain_elapsed = start.elapsed();
    let attempts = shared.admission_attempts.load(Ordering::Relaxed);
    assert_eq!(attempts, count);
    println!("{count} edges: {attempts} admission attempts in {post_elapsed:?}, {visits} applications in {drain_elapsed:?}");
    if visits != count {
        return Err((visits, count));
    }
    assert!(frame.drain().lifecycle.is_empty());
    assert_eq!(shared.lifecycle_visits.load(Ordering::Relaxed), count);
    assert_eq!(batch.lifecycle.len(), count);
    for (at, record) in batch.lifecycle.into_iter().enumerate() {
        assert_eq!(
            record,
            StampedLifecycle {
                edge: Lifecycle::TrimMemory(at as i32),
                at_ns: at as u64,
                input_ns: 0,
            }
        );
    }
    Ok(())
}

#[test]
fn lifecycle_work_is_one_admission_and_application_per_edge() {
    for count in [4, 32] {
        lifecycle_work(count, |_| {}).unwrap();
    }
}

#[test]
fn seeded_duplicate_lifecycle_application_exceeds_the_work_bound() {
    for count in [4, 32] {
        let refusal = lifecycle_work(count, |shared| {
            let mut discarded = (**shared.state.load()).clone();
            shared.apply_lifecycle(&mut discarded);
        })
        .unwrap_err();
        assert_eq!(refusal, (2 * count, count));
    }
}

fn late_completion(record_early: bool) -> Result<(), &'static str> {
    let bound = Duration::from_millis(20);
    let (main, mut frame) = ShellCrossing::with_bound(bound).split();
    let id = main.open_window((), facts(), 100, 100).unwrap();
    let window = frame.drain().window.unwrap();
    let (ending, wait_for_end) = channel();
    let (completed, wait_for_completion) = channel();
    let wait_for_completion = Mutex::new(wait_for_completion);
    let early = Instant::now();
    frame.register_wake(Arc::new(move || {
        ending.send(Instant::now()).unwrap();
        wait_for_completion.lock().unwrap().recv().unwrap();
    }));
    thread::scope(|scope| {
        scope.spawn(move || {
            let end_posted = wait_for_end.recv_timeout(TEST_WAIT).unwrap();
            // Wake is called after the holder computes its deadline. Suspend
            // that caller until the frame completes beyond the deadline.
            while let Some(remaining) = (end_posted + bound).checked_duration_since(Instant::now())
            {
                thread::sleep(remaining);
            }
            let latch = window.id.end.clone();
            drop(window);
            if record_early {
                latch.completed.store(Some(Arc::new(early)));
            }
            completed.send(()).unwrap();
        });
        if main.surface_destroyed(&id, 200) != WaitOutcome::TimedOut {
            return Err("completion after the absolute deadline hid a timeout");
        }
        assert_eq!(main.window_timeouts(), 1);
        assert_eq!(main.surface_destroyed(&id, 300), WaitOutcome::Completed);
        assert_eq!(main.window_timeouts(), 1);
        Ok(())
    })
}

#[test]
fn a_holder_resuming_after_a_late_completion_still_counts_the_timeout() {
    late_completion(false).unwrap();
}

#[test]
fn seeded_untimed_completion_hides_a_missed_deadline() {
    assert_eq!(
        late_completion(true),
        Err("completion after the absolute deadline hid a timeout")
    );
}

fn replacing_timed_out_and_staged_owners(
    after_resize: impl FnOnce(&Arc<Shared<Option<SlowOwner>>>),
) -> Result<(), &'static str> {
    use crate::boundary::handlers::Surface;

    let (released_a, releases_a) = channel();
    let (released_b, releases_b) = channel();
    let (main, mut frame) = ShellCrossing::with_bound(Duration::from_millis(20)).split();
    let mut surface = Surface::open(main, || (1, 1), Arc::new(|_| panic!()), |_| Ok(())).unwrap();
    surface.insets([[0; 4]; 4], 2.0, 100).unwrap();
    surface.created(1, Some(Some(SlowOwner(released_a))), (100, 10));
    surface.changed(1, 100, 200, 2.0, 101).unwrap();
    assert_eq!(surface.destroyed(1, 101), Some(WaitOutcome::TimedOut));
    let (drain, wait) = channel();
    let frame = thread::spawn(move || {
        wait.recv().unwrap();
        frame.drain()
    });
    let frame_thread = frame.thread().id();
    let start = Instant::now();
    surface.created(2, Some(Some(SlowOwner(released_b))), (200, 20));
    surface.created(3, Some(None), (300, 30));
    surface.changed(3, 120, 240, 2.0, 101).unwrap();
    after_resize(&surface.main.0.shared);
    let elapsed = start.elapsed();
    let inline = releases_a.try_recv().is_ok() || releases_b.try_recv().is_ok();
    drain.send(()).unwrap();
    let batch = frame.join().unwrap();
    if inline || elapsed >= Duration::from_millis(250) {
        return Err("replacement waited for an owner on the Activity thread");
    }
    assert_eq!(batch.facts.unwrap().1.width_px, 120);
    assert!(batch.window.is_some());
    assert_eq!(releases_a.try_recv(), Ok(frame_thread));
    assert_eq!(releases_b.try_recv(), Ok(frame_thread));
    Ok(())
}

#[test]
fn replacement_callbacks_leave_timed_out_and_staged_owners_on_the_frame() {
    replacing_timed_out_and_staged_owners(|_| {}).unwrap();
}

#[test]
fn seeded_replacement_releases_displaced_owners_on_the_activity() {
    let reason = replacing_timed_out_and_staged_owners(|shared| {
        let handoff = shared.update(|state| state.windows.drain());
        drop(handoff.take(shared));
    })
    .unwrap_err();
    assert_eq!(
        reason,
        "replacement waited for an owner on the Activity thread"
    );
}

fn handoff_work(
    trims: usize,
    extra_work: impl FnOnce(&Shared<()>),
) -> Result<(), (&'static str, usize, usize)> {
    use crate::boundary::handlers::Surface;
    use crate::{Insets, Phase, PointerSample};

    let (main, mut frame) = ShellCrossing::new().split();
    let mut surface = Surface::open(main, || (1, 1), Arc::new(|_| panic!()), |_| Ok(())).unwrap();
    surface.insets([[0; 4]; 4], 2.0, 100).unwrap();
    surface.created(1, Some(()), (100, 10));
    surface.changed(1, 100, 200, 2.0, 101).unwrap();
    assert!(surface.main.lifecycle(Lifecycle::Resume, 101, 11));
    assert!(surface
        .main
        .lifecycle(Lifecycle::WindowFocus(true), 102, 12));
    let window = frame.drain().window.unwrap();
    for _ in 0..trims {
        assert!(surface.main.lifecycle(Lifecycle::TrimMemory(1), 200, 20));
    }
    let shared = surface.main.0.shared.clone();
    let before = shared.exchanges.load(Ordering::Relaxed);
    let before_applications = shared.lifecycle_visits.load(Ordering::Relaxed);
    let started = Instant::now();
    let (entered, suspended) = channel();
    let (resume, wait) = channel();
    let batch = thread::scope(|scope| {
        let consumer_frame = &mut frame;
        let consumer = scope.spawn(move || {
            consumer_frame.drain_with(|| {
                entered.send(()).unwrap();
                wait.recv_timeout(TEST_WAIT).unwrap();
            })
        });
        suspended.recv_timeout(TEST_WAIT).unwrap();
        surface
            .insets([[1, 2, 3, 4], [0; 4], [0; 4], [0; 4]], 3.0, 101)
            .unwrap();
        extra_work(&shared);
        assert!(surface.main.input(Input::Pointer(PointerSample {
            id: 0,
            phase: Phase::Down,
            at_ns: 31,
            x_px: 3.0,
            y_px: 6.0,
            density: 1.0,
            primary: false,
        })));
        surface.created(2, Some(()), (400, 40));
        resume.send(()).unwrap();
        consumer.join().unwrap()
    });
    let exchanges = shared.exchanges.load(Ordering::Relaxed) - before;
    let applications = shared.lifecycle_visits.load(Ordering::Relaxed) - before_applications;
    // Three posts, a stale drain, and its retry. The input post and the stale
    // drain each apply the retained edges, and the fresh drain applies none.
    let exchange_limit = 5;
    let application_limit = 2 * trims;
    println!(
        "{trims} retained trims: {exchanges}/{exchange_limit} snapshot exchanges, \
         {applications}/{application_limit} lifecycle applications in {:?}",
        started.elapsed()
    );
    if exchanges > exchange_limit {
        return Err(("snapshot exchanges", exchanges, exchange_limit));
    }
    if applications > application_limit {
        return Err(("lifecycle applications", applications, application_limit));
    }
    assert_eq!(exchanges, exchange_limit);
    assert_eq!(applications, application_limit);
    assert!(batch.window.is_none());
    assert_eq!(batch.lifecycle.len(), trims);
    assert_eq!(
        batch.inputs,
        [Input::Pointer(PointerSample {
            id: 0,
            phase: Phase::Down,
            at_ns: 31,
            x_px: 3.0,
            y_px: 6.0,
            density: 3.0,
            primary: false,
        })]
    );
    let (id, reported) = batch.facts.unwrap();
    assert_eq!(id, window.id());
    assert_eq!(
        (reported.status, reported.density),
        (Insets([1, 2, 3, 4]), 3.0)
    );
    assert_eq!(reported.derive().unwrap().pixels, [100, 200]);
    surface.changed(2, 120, 240, 2.0, 101).unwrap();
    frame.drain().window.unwrap();
    let before = shared.exchanges.load(Ordering::Relaxed);
    assert!(frame.drain().inputs.is_empty());
    assert_eq!(shared.exchanges.load(Ordering::Relaxed), before);
    Ok(())
}

#[test]
fn a_suspended_drain_hands_off_view_and_touch_with_bounded_snapshot_work() {
    for trims in [4, 32] {
        handoff_work(trims, |_| {}).unwrap();
    }
}

#[test]
fn seeded_redundant_snapshot_exchange_exceeds_the_handoff_work_bound() {
    for trims in [4, 32] {
        let refusal = handoff_work(trims, |shared| shared.update(|_| {})).unwrap_err();
        assert_eq!(refusal, ("snapshot exchanges", 6, 5));
    }
}

#[test]
fn seeded_extra_retry_application_exceeds_the_handoff_work_bound() {
    for trims in [4, 32] {
        let refusal = handoff_work(trims, |shared| {
            let mut discarded = (**shared.state.load()).clone();
            shared.apply_lifecycle(&mut discarded);
        })
        .unwrap_err();
        assert_eq!(refusal, ("lifecycle applications", 3 * trims, 2 * trims));
    }
}

fn stalled_frame_windows(complete_early: bool) -> Result<(), &'static str> {
    use crate::boundary::handlers::Surface;

    // One attached owner and three undisposed holder offers.
    const LIMIT: u32 = 4;
    for cycles in [8, 64] {
        let (main, mut frame) = ShellCrossing::with_bound(Duration::ZERO).split();
        let (report, reports) = channel();
        let mut surface = Surface::open(
            main,
            || (1, 1),
            Arc::new(move |result| report.send(result).unwrap()),
            |_| Ok(()),
        )
        .unwrap();
        let (released, drops) = channel();
        let start = Instant::now();
        surface.insets([[0; 4]; 4], 2.0, 100).unwrap();
        surface.created(1, Some(Owner(1, released.clone())), (1, 1));
        surface.changed(1, 100, 200, 2.0, 101).unwrap();
        let attached = frame.drain().window.unwrap();
        assert_eq!(surface.destroyed(1, 2), Some(WaitOutcome::TimedOut));
        if complete_early {
            attached.id.end.complete();
        }
        for cycle in 2..=cycles {
            let token = i64::from(cycle);
            let at = u64::from(cycle) * 3;
            surface.created(token, Some(Owner(cycle, released.clone())), (at, at));
            surface.changed(token, 100, 200, 2.0, 101).unwrap();
            let waited = surface.destroyed(token, at + 1);
            if cycle <= LIMIT {
                assert_eq!(waited, Some(WaitOutcome::TimedOut));
                assert!(drops.try_recv().is_err(), "released a handed-over owner");
            } else {
                if waited.is_some() {
                    return Err("admitted a holder after the window bound");
                }
                assert_eq!(drops.try_recv(), Ok(cycle));
            }
            let state = surface.main.0.shared.state.load();
            assert_eq!(
                state.windows.retired_count(),
                cycle.min(LIMIT).saturating_sub(2) as usize
            );
        }
        let reports = reports.try_iter().collect::<Vec<_>>();
        assert_eq!(reports.len(), 1);
        assert!(reports[0].is_err());
        assert_eq!(surface.main.window_timeouts(), LIMIT as usize);
        assert!(attached.end_requested());
        println!(
            "{cycles} holder cycles: {LIMIT} pinned owners in {:?}",
            start.elapsed()
        );

        // Model a late return after the crossing has been abandoned.
        let batch = frame.drain();
        assert!(batch.window.is_none() && batch.facts.is_none());
        assert_eq!(
            batch.lifecycle,
            [StampedLifecycle {
                edge: Lifecycle::Destroy,
                at_ns: 15,
                input_ns: 15,
            }]
        );
        assert_eq!(drops.try_iter().collect::<Vec<_>>(), [2, 3, 4]);
        drop(attached);
        assert_eq!(drops.try_recv(), Ok(1));
        assert!(surface.main.0.shared.state.load().windows.is_empty());
        surface.created(1000, Some(Owner(1000, released)), (1000, 1000));
        assert_eq!(drops.try_recv(), Ok(1000));
        assert_eq!(surface.destroyed(1000, 1001), None);
    }
    Ok(())
}

#[test]
fn a_stalled_frame_pins_only_a_bounded_set_of_windows() {
    stalled_frame_windows(false).unwrap();
}

#[test]
fn seeded_completing_a_live_window_early_admits_an_extra_holder() {
    assert_eq!(
        stalled_frame_windows(true),
        Err("admitted a holder after the window bound")
    );
}

fn duplicate_facts(exchange: bool) -> Result<(), usize> {
    let (main, mut frame) = ShellCrossing::new().split();
    let raw = facts();
    let id = main.open_window((), raw, 100, 100).unwrap();
    let shared = &main.0.shared;
    let assert_unchanged = || {
        let before = shared.exchanges.load(Ordering::Relaxed);
        assert!(main.update_facts(&id, raw));
        if exchange {
            shared.update(|_| {});
        }
        let count = shared.exchanges.load(Ordering::Relaxed) - before;
        if count == 0 {
            Ok(())
        } else {
            Err(count)
        }
    };
    assert_unchanged()?;
    let batch = frame.drain();
    let _window = batch.window.unwrap();
    assert_eq!(batch.facts, Some((id.clone(), raw)));
    assert_unchanged()?;
    assert!(frame.drain().facts.is_none());
    Ok(())
}

#[test]
fn duplicate_facts_do_not_exchange_crossing_snapshots() {
    duplicate_facts(false).unwrap();
}

#[test]
fn seeded_exchanging_unchanged_facts_exceeds_zero_exchange_bound() {
    assert_eq!(duplicate_facts(true), Err(1));
}

fn open_window_focus_loss(input_ns: u64) -> Result<(), VecDeque<Input>> {
    let (main, mut frame) = ShellCrossing::new().split();
    assert!(main.lifecycle(Lifecycle::Resume, 100, 10));
    assert!(main.lifecycle(Lifecycle::WindowFocus(true), 200, 20));
    assert_eq!(frame.drain().inputs.len(), 1);
    for _ in 0..4 {
        assert!(main.open_window((), facts(), 300, 30).is_some());
    }
    assert!(main.open_window((), facts(), 400, input_ns).is_none());
    let batch = frame.drain();
    assert_eq!(
        batch.lifecycle,
        [StampedLifecycle {
            edge: Lifecycle::Destroy,
            at_ns: 400,
            input_ns,
        }]
    );
    (batch.inputs
        == [Input::Focus {
            focused: false,
            at_ns: 40,
            wall_ns: 400,
        }])
    .then_some(())
    .ok_or(batch.inputs)
}

#[test]
fn an_open_window_capacity_close_uses_the_monotonic_input_stamp() {
    open_window_focus_loss(40).unwrap();
}

#[test]
fn seeded_wall_stamp_on_window_capacity_close_skews_focus_input() {
    assert_eq!(
        open_window_focus_loss(400),
        Err(VecDeque::from([Input::Focus {
            focused: false,
            at_ns: 400,
            wall_ns: 400,
        }]))
    );
}

pub(crate) fn exchange_unchanged<W: Send + 'static>(main: &MainHandle<W>) {
    main.0.shared.update(|_| ());
}

pub(crate) fn pending_lifecycle_visits<W: Send + 'static>(main: &MainHandle<W>) -> usize {
    main.0.shared.lifecycle_visits.load(Ordering::Relaxed)
}

pub(crate) fn motion_work<W: Send + 'static>(main: &MainHandle<W>) -> [usize; 3] {
    let state = main.0.shared.state.load();
    [
        state.inputs.pointer_index_checks,
        state.inputs.projection_checks,
        state.inputs.move_sample_checks,
    ]
}

mod publication;
