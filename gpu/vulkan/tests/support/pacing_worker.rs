use super::*;
use std::sync::mpsc::{self, Receiver, SyncSender};
use worker::{Control, Worker};

struct Exit {
    entered: mpsc::Sender<()>,
    release: Receiver<()>,
}

impl Drop for Exit {
    fn drop(&mut self) {
        self.entered.send(()).unwrap();
        let _ = self.release.recv_timeout(Duration::from_secs(5));
    }
}

thread_local! {
    static LOOPER: RefCell<Option<Exit>> = const { RefCell::new(None) };
}

struct Stop(SyncSender<()>);

impl Control for Stop {
    fn stop(&self) {
        let _ = self.0.try_send(());
    }
}

#[derive(Default)]
struct ThreadSource {
    worker: Option<Worker<Stop>>,
    sink: Option<UpdateSink>,
    exit: Option<Exit>,
    startup: Option<(mpsc::Sender<()>, Receiver<()>)>,
    stopped: Option<mpsc::Sender<()>>,
}

impl UpdateSource for ThreadSource {
    fn now(&self) -> u64 {
        monotonic_ns()
    }

    fn start(&mut self, sink: UpdateSink) -> Result<(), String> {
        let exit = self.exit.take();
        let stopped = self.stopped.take();
        // Hold the replacement's startup, after the first thread has retired.
        let startup = if exit.is_none() {
            self.startup.take()
        } else {
            None
        };
        let (stop, ending) = mpsc::sync_channel(1);
        let (ready, opened) = mpsc::sync_channel(1);
        let frame = thread::current();
        let handle = thread::spawn(move || {
            LOOPER.with(|looper| *looper.borrow_mut() = exit);
            if let Some((entered, release)) = startup {
                entered.send(()).unwrap();
                let _ = release.recv_timeout(Duration::from_secs(5));
            }
            let _ = ready.send(Ok(()));
            frame.unpark();
            if ending.recv().is_ok()
                && let Some(stopped) = stopped
            {
                let _ = stopped.send(());
            }
        });
        self.worker = Some(Worker::new(Stop(stop), handle, opened));
        self.sink = Some(sink);
        Ok(())
    }

    fn ready(&mut self) -> Result<bool, String> {
        self.worker.as_mut().unwrap().ready()
    }

    fn resume(&mut self) {}

    fn stop(&mut self) {
        self.worker.as_mut().unwrap().stop();
    }

    fn end(&mut self, until: Instant) -> Result<bool, String> {
        Worker::close(&mut self.worker, until)
    }

    fn park(&mut self, duration: Option<Duration>) {
        match duration {
            Some(duration) => thread::park_timeout(duration),
            None => thread::park(),
        }
    }
}

fn held_executor() -> (
    VulkanFrameExecutor<ThreadSource>,
    Receiver<()>,
    mpsc::Sender<()>,
) {
    let (entered, exiting) = mpsc::channel();
    let (release, stalled) = mpsc::channel();
    let source = ThreadSource {
        exit: Some(Exit {
            entered,
            release: stalled,
        }),
        ..Default::default()
    };
    let mut executor = VulkanFrameExecutor::with_source(source, Default::default(), false, None);
    executor.updates(true).unwrap();
    (executor, exiting, release)
}

#[test]
fn native_worker_shutdown_times_out_then_joins_the_retained_handle() {
    let (mut executor, exiting, release) = held_executor();
    let began = Instant::now();
    assert!(
        executor
            .stop_source(began + Duration::from_millis(10))
            .is_err()
    );
    exiting.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(began.elapsed() < Duration::from_millis(500));
    assert!(executor.source.worker.is_some());
    release.send(()).unwrap();
    executor.updates(false).unwrap();
    assert!(executor.source.worker.is_none());
}

#[cfg(feature = "surface-tests")]
pub(crate) fn final_drop_spends_only_one_deadline_on_a_worker_in_thread_local_destruction() {
    let (mut executor, exiting, release) = held_executor();
    let device: crate::PacedVulkanDevice =
        crate::GraphicsQueue::open_for(Default::default(), false, true, None).unwrap();
    let (entered, running) = mpsc::channel();
    let (finish, held) = mpsc::channel();
    let trace = device.cx.trace.clone();
    trace.borrow_mut().boundary = Some(crate::surface_boundary::Boundary {
        idle_return: Some((entered, held)),
        ..Default::default()
    });
    assert_eq!(
        device.cx.idle_until(Instant::now()),
        Err(crate::vk::Result::TIMEOUT)
    );
    running.recv_timeout(Duration::from_secs(2)).unwrap();
    let error = executor.recover(Some(device), 2).err().unwrap();
    assert!(error.contains("did not close"), "{error}");
    exiting.recv_timeout(Duration::from_secs(2)).unwrap();
    let began = Instant::now();
    drop(executor);
    let elapsed = began.elapsed();
    release.send(()).unwrap();
    finish.send(()).unwrap();
    eprintln!("final shutdown with held looper and queue wait returned in {elapsed:?}");
    assert!(trace.borrow().boundary.as_ref().unwrap().abandoned);
    assert!(elapsed >= crate::present::BOUND, "{elapsed:?}");
    assert!(
        elapsed < Duration::from_millis(1_500),
        "shared drop deadline exceeded: {elapsed:?}"
    );
}

#[test]
fn native_worker_readiness_timeout_keeps_the_worker_for_shutdown() {
    let (started, starting) = mpsc::channel();
    let (open, opening) = mpsc::channel();
    let (stopped, stopping) = mpsc::channel();
    let source = ThreadSource {
        startup: Some((started, opening)),
        stopped: Some(stopped),
        ..Default::default()
    };
    let mut executor = VulkanFrameExecutor::with_source(source, Default::default(), false, None);
    let began = Instant::now();
    let error = executor.updates(true).unwrap_err();
    assert!(error.contains("did not become ready"), "{error}");
    assert!(began.elapsed() < Duration::from_millis(1_750));
    starting.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(executor.source.worker.is_some());
    open.send(()).unwrap();
    stopping
        .recv_timeout(Duration::from_millis(500))
        .expect("startup timeout must signal stop before the next executor call");
    executor.updates(false).unwrap();
    assert!(executor.source.worker.is_none());
}

#[test]
fn active_wait_bounds_retirement_and_startup_without_a_caller_deadline() {
    let (mut executor, exiting, release) = held_executor();
    let sink = executor.source.sink.as_ref().unwrap();
    sink.exited("worker lost".into());
    let (entered, starting) = mpsc::channel();
    let (open, opening) = mpsc::channel();
    executor.source.startup = Some((entered, opening));
    let wake = NoticeWake::default();
    wake.bind();
    assert_eq!(
        executor.wait(&wake.arm(), None, 10).unwrap_err(),
        "worker lost"
    );

    let bounded_wait = |executor: &mut VulkanFrameExecutor<ThreadSource>, reason: &str| {
        let (cancel, watchdog) = mpsc::channel();
        thread::scope(|scope| {
            let signal = wake.arm();
            scope.spawn(move || {
                if watchdog.recv_timeout(Duration::from_millis(1_750)).is_err() {
                    signal.signal();
                }
            });
            let result = executor.wait(&wake.arm(), None, 10);
            cancel.send(()).ok();
            assert!(
                matches!(result, Err(error) if error.contains(reason)),
                "expected {reason} before watchdog wake"
            );
        });
    };
    bounded_wait(&mut executor, "did not close");
    exiting.recv_timeout(Duration::from_secs(2)).unwrap();
    release.send(()).unwrap();
    bounded_wait(&mut executor, "did not become ready");
    starting.recv_timeout(Duration::from_secs(2)).unwrap();
    open.send(()).unwrap();
    executor.updates(false).unwrap();
}

fn interrupt_wait(executor: &mut VulkanFrameExecutor<ThreadSource>, wake: &NoticeWake) {
    let armed = wake.arm();
    let signal = wake.arm();
    let began = Instant::now();
    thread::scope(|scope| {
        scope.spawn(move || {
            thread::sleep(Duration::from_millis(3));
            signal.signal();
        });
        let due = monotonic_ns() + 500_000_000;
        assert!(matches!(
            executor.wait(&armed, Some(due), 0).unwrap(),
            Wait::Wake
        ));
    });
    assert!(began.elapsed() < Duration::from_millis(100));
}

fn deadline_during_restart(executor: &mut VulkanFrameExecutor<ThreadSource>, wake: &NoticeWake) {
    let due = monotonic_ns() + 10_000_000;
    let began = Instant::now();
    assert!(matches!(
        executor.wait(&wake.arm(), Some(due), 0).unwrap(),
        Wait::Deadline
    ));
    assert!(
        began.elapsed() < Duration::from_millis(250),
        "{:?}",
        began.elapsed()
    );
    interrupt_wait(executor, wake);
}

#[test]
fn active_wait_observes_deadline_and_wake_during_retirement_and_startup() {
    let (mut executor, exiting, release) = held_executor();
    let (started, starting) = mpsc::channel();
    let (open, opening) = mpsc::channel();
    executor.source.startup = Some((started, opening));
    assert!(
        executor
            .updates(false)
            .unwrap_err()
            .contains("did not close")
    );
    exiting.recv_timeout(Duration::from_secs(2)).unwrap();
    let wake = NoticeWake::default();
    wake.bind();
    deadline_during_restart(&mut executor, &wake);
    assert!(matches!(executor.source_state, SourceState::Retiring(_)));

    // The only signal to this wait comes after it collects the old worker
    // and launches the replacement. Its own deadline stays well beyond that.
    let armed = wake.arm();
    let signal = wake.arm();
    thread::scope(|scope| {
        scope.spawn(move || {
            thread::sleep(Duration::from_millis(3));
            release.send(()).unwrap();
            starting.recv_timeout(Duration::from_secs(2)).unwrap();
            signal.signal();
        });
        let due = monotonic_ns() + 2_000_000_000;
        assert!(matches!(
            executor.wait(&armed, Some(due), 0).unwrap(),
            Wait::Wake
        ));
    });
    deadline_during_restart(&mut executor, &wake);
    assert!(matches!(executor.source_state, SourceState::Starting(_)));

    open.send(()).unwrap();
    let next = executor.source.sink.as_ref().unwrap().clone();
    thread::scope(|scope| {
        scope.spawn(move || {
            let until = Instant::now() + Duration::from_secs(2);
            let request = loop {
                if let Some(request) = next.requested() {
                    break request;
                }
                assert!(
                    Instant::now() < until,
                    "replacement readiness went unobserved"
                );
                thread::sleep(Duration::from_millis(1));
            };
            let at = monotonic_ns();
            next.publish(
                request,
                DisplayUpdate {
                    at,
                    target: at + 1_000_000_000,
                    period: 10,
                },
            );
        });
        let due = monotonic_ns() + 2_000_000_000;
        assert!(matches!(
            executor
                .wait(&wake.arm(), Some(due), 1_000_000_000)
                .unwrap(),
            Wait::Update { period: 10, .. }
        ));
    });
}

#[test]
fn enable_near_retirement_deadline_refuses_a_late_exit() {
    check_late_worker(Duration::from_millis(20));
}

#[test]
#[should_panic(expected = "late worker must exceed the retirement deadline")]
fn seeded_enable_renews_a_retiring_workers_deadline() {
    check_late_worker(crate::present::BOUND);
}

fn check_late_worker(retirement: Duration) {
    let (mut executor, exiting, release) = held_executor();
    executor.retire_source();
    exiting.recv_timeout(Duration::from_secs(2)).unwrap();

    let began = Instant::now();
    executor.source_state = SourceState::Retiring(began + retirement);
    let late = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        release.send(()).unwrap();
    });
    let enabled = executor.updates(true);
    late.join().unwrap();
    assert_eq!(
        enabled.expect_err("late worker must exceed the retirement deadline"),
        SHUTDOWN_TIMEOUT
    );
    executor.updates(true).unwrap();
    assert!(executor.source_state == SourceState::Running);
    executor.updates(false).unwrap();
}
