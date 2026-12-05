//! The kept compile threads alone, with tasks that touch no driver.
use super::*;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

/// A deadlock's watchdog, outside what any test's body waits for.
const WATCHDOG: Duration = Duration::from_secs(120);

fn kept(threads: usize) -> Kept {
    let mut kept: Kept = Kept::default();
    kept.grow(threads, || None, || Ok(()));
    kept
}

/// Runs a test's body on a thread of its own and holds it to end: a batch that waits for a
/// thread that is gone never returns.
fn bounded(body: impl FnOnce() + Send + 'static) {
    let (done, ended) = mpsc::channel();
    std::thread::spawn(move || {
        body();
        let _ = done.send(());
    });
    let ended = ended.recv_timeout(WATCHDOG);
    ended.expect("the body ended neither whole nor in time");
}

fn counting(count: &Arc<AtomicUsize>) -> Task {
    let count = count.clone();
    Box::new(move || {
        count.fetch_add(1, Ordering::AcqRel);
    })
}

/// Tasks given to kept threads so far.
fn given(kept: &Kept) -> u64 {
    kept.tally().given.load(Ordering::Acquire)
}

/// A batch whose tasks each say which thread ran them.
fn naming(count: usize, ran: &Arc<Mutex<Vec<std::thread::ThreadId>>>) -> Vec<Task> {
    let task = |_| {
        let ran = ran.clone();
        Box::new(move || ran.lock().unwrap().push(std::thread::current().id())) as Task
    };
    (0..count).map(task).collect()
}

/// Threads are made once, to seven at most, and serve batch after batch until the end, when
/// each is joined.
#[test]
fn threads_are_made_once_to_seven_at_most_and_joined_at_the_end() {
    let mut kept = kept(3);
    assert_eq!(kept.count(), 3);
    kept.grow(2, || None, || Ok(()));
    assert_eq!((kept.count(), kept.tally().read()), (3, [3, 0, 0]));
    kept.grow(64, || None, || Ok(()));
    assert_eq!(kept.count(), MOST);
    let ran = Arc::new(AtomicUsize::new(0));
    for batch in 1..=3 {
        kept.run((0..8).map(|_| counting(&ran)).collect());
        assert_eq!(ran.load(Ordering::Acquire), 8 * batch);
        assert_eq!(kept.tally().read(), [7, 0, 0], "batch {batch}");
    }
    kept.end();
    assert_eq!((kept.count(), kept.tally().read()), (0, [7, 7, 7]));
}

/// A batch with no task for a kept thread wakes none: an empty batch, and a lone task, which
/// the asking thread runs. A batch of three wakes the parked threads once.
#[test]
fn a_batch_with_no_task_for_a_kept_thread_wakes_none() {
    let here = std::thread::current().id();
    let mut kept = kept(2);
    let woken = |kept: &Kept| kept.tally().woken.load(Ordering::Acquire);
    let ran = Arc::new(Mutex::new(Vec::new()));
    kept.run(vec![]);
    kept.run(naming(1, &ran));
    assert_eq!((woken(&kept), given(&kept)), (0, 0));
    assert_eq!(*ran.lock().unwrap(), [here]);
    kept.run(naming(3, &ran));
    assert_eq!((woken(&kept), given(&kept)), (1, 2));
    kept.end();
}

/// A task that panics on a kept thread ends alone: the batch ends, and both threads serve
/// the next one, whose two other tasks are in flight together, one on each. Each wait is for
/// a task to say it has begun, and none is for a time.
#[test]
fn a_task_that_panics_on_a_kept_thread_does_not_take_the_threads_with_it() {
    // A panic dealt in place of a compilation's answer: no phone is given this test.
    crate::trace::injected();
    bounded(|| {
        let here = std::thread::current().id();
        let mut kept = kept(2);
        // The asking thread holds its own task until a kept thread has begun the one that
        // panics, so the panic is a kept thread's.
        let (began, begun) = mpsc::channel();
        let first: Task = Box::new(move || {
            let on: std::thread::ThreadId = begun.recv().unwrap();
            assert_ne!(on, here, "the panic occurred on the asking thread");
        });
        let panics: Task = Box::new(move || {
            began.send(std::thread::current().id()).unwrap();
            panic!("seeded task panic on a kept thread");
        });
        let ran = Arc::new(AtomicUsize::new(0));
        let said = ran.clone();
        let first: Task = Box::new(move || {
            first();
            said.fetch_add(1, Ordering::AcqRel);
        });
        kept.run(vec![first, panics]);
        assert_eq!(ran.load(Ordering::Acquire), 1, "the asking thread's task");
        assert_eq!((kept.count(), kept.tally().read()), (2, [2, 0, 0]));

        // The asking thread holds its task until each of the two others has begun, and each
        // of those holds its thread until then: they are on two kept threads.
        let (began, begun) = mpsc::channel();
        let met = Arc::new(Mutex::new(Vec::new()));
        let release = Arc::new(AtomicBool::new(false));
        let mut tasks: Vec<Task> = vec![{
            let (met, release) = (met.clone(), release.clone());
            Box::new(move || {
                let both = [begun.recv().unwrap(), begun.recv().unwrap()];
                *met.lock().unwrap() = both.to_vec();
                release.store(true, Ordering::Release);
            })
        }];
        for _ in 0..2 {
            let (began, release) = (began.clone(), release.clone());
            tasks.push(Box::new(move || {
                began.send(std::thread::current().id()).unwrap();
                while !release.load(Ordering::Acquire) {
                    std::thread::yield_now();
                }
            }));
        }
        kept.run(tasks);
        let met = met.lock().unwrap().clone();
        assert!(
            met.len() == 2 && met[0] != met[1] && !met.contains(&here),
            "kept threads in flight: {met:?}"
        );
        kept.end();
        assert_eq!(kept.tally().read(), [2, 2, 2]);
    });
}

/// Says a task was dropped, run or unrun.
struct Dropped(mpsc::Sender<()>);

impl Drop for Dropped {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

/// The end drops unrun every task no thread has begun and returns only when the task a
/// thread is running has ended: the running task here ends only once the two that wait have
/// been dropped.
#[test]
fn the_end_drops_what_waits_and_joins_what_runs() {
    bounded(|| {
        let mut kept = kept(1);
        let (began, begun) = mpsc::channel();
        let (dropped, drops) = mpsc::channel();
        let ran = Arc::new(AtomicUsize::new(0));
        let ended = Arc::new(AtomicBool::new(false));
        let running: Task = {
            let ended = ended.clone();
            Box::new(move || {
                began.send(()).unwrap();
                drops.recv().unwrap();
                drops.recv().unwrap();
                ended.store(true, Ordering::Release);
            })
        };
        let waiting = || -> Task {
            let (dropped, ran) = (Dropped(dropped.clone()), ran.clone());
            Box::new(move || {
                ran.fetch_add(1, Ordering::AcqRel);
                drop(dropped);
            })
        };
        kept.leave(vec![running, waiting(), waiting()]);
        begun.recv().unwrap();
        kept.end();
        assert_eq!(ran.load(Ordering::Acquire), 0, "waiting tasks run");
        assert!(ended.load(Ordering::Acquire), "the running task ended");
        assert_eq!((kept.count(), kept.tally().read()), (0, [1, 1, 1]));
    });
}

/// An end by a deadline leaves a thread that is still inside a task, and says so at once.
/// The thread is then asked for nothing and none is made beside it, so a batch is the asking
/// thread's alone; an end after the task has returned joins it, and threads are made again.
#[test]
fn an_end_by_a_deadline_leaves_a_thread_inside_its_task_for_a_later_end_to_join() {
    // A wait that runs out on a thread held in its task: no phone is given this test.
    crate::trace::injected();
    bounded(|| {
        let here = std::thread::current().id();
        let mut kept = kept(1);
        let (began, begun) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        kept.leave(vec![Box::new(move || {
            began.send(()).unwrap();
            released.recv().unwrap();
        })]);
        begun.recv().unwrap();
        assert!(!kept.end_by(Some(Instant::now())).unwrap());
        assert_eq!((kept.count(), kept.tally().read()), (1, [1, 0, 0]));
        kept.grow(MOST, || None, || Ok(()));
        let ran = Arc::new(Mutex::new(Vec::new()));
        kept.run(naming(3, &ran));
        assert_eq!((kept.count(), given(&kept)), (1, 1));
        assert_eq!(*ran.lock().unwrap(), vec![here; 3]);
        release.send(()).unwrap();
        kept.end();
        assert_eq!((kept.count(), kept.tally().read()), (0, [1, 1, 1]));
        kept.grow(2, || None, || Ok(()));
        kept.run(naming(3, &ran));
        assert_eq!((kept.count(), given(&kept)), (2, 3));
    });
}

#[test]
fn an_end_by_a_deadline_retains_a_worker_in_thread_local_destruction() {
    struct Exit(mpsc::Sender<()>, mpsc::Receiver<()>);
    impl Drop for Exit {
        fn drop(&mut self) {
            self.0.send(()).unwrap();
            let _ = self.1.recv_timeout(Duration::from_millis(500));
        }
    }

    thread_local! {
        static EXIT: std::cell::RefCell<Option<Exit>> = const { std::cell::RefCell::new(None) };
    }

    let mut kept = kept(1);
    let (entered, exiting) = mpsc::channel();
    let (release, stalled) = mpsc::channel();
    let mut setup = Some(Exit(entered, stalled));
    let (ready, installed) = mpsc::channel();
    kept.leave(vec![Box::new(move || {
        EXIT.with(|exit| *exit.borrow_mut() = setup.take());
        ready.send(()).unwrap();
    })]);
    installed.recv_timeout(Duration::from_secs(2)).unwrap();
    let began = Instant::now();
    let closed = kept
        .end_by(Some(began + Duration::from_millis(40)))
        .unwrap();
    let elapsed = began.elapsed();
    exiting.recv_timeout(Duration::from_secs(2)).unwrap();
    let retained = (kept.count(), kept.tally().read());
    let _ = release.send(());
    kept.end();
    assert!(!closed, "thread-local destructor was still running");
    assert!(elapsed < Duration::from_millis(300), "{elapsed:?}");
    assert_eq!(retained, (1, [1, 1, 0]));
    assert_eq!((kept.count(), kept.tally().read()), (0, [1, 1, 1]));
}

/// No batch waits for a thread that is starting or warming: the asking thread makes every
/// task no kept thread has begun. The one kept thread is held inside its warming task until
/// the batch has returned.
#[test]
fn the_asking_thread_makes_what_no_kept_thread_has_begun() {
    bounded(|| {
        let mut kept: Kept = Kept::default();
        let (release, held) = mpsc::channel::<()>();
        let mut warm = Some(Box::new(move || held.recv().unwrap()) as Task);
        kept.grow(1, || warm.take(), || Ok(()));
        let made = Arc::new(Mutex::new(Vec::new()));
        kept.run(naming(3, &made));
        assert_eq!(*made.lock().unwrap(), vec![std::thread::current().id(); 3]);
        release.send(()).unwrap();
        kept.end();
        assert_eq!(kept.tally().read(), [1, 1, 1]);
    });
}

/// Threads are kept whole or not at all, and a thread that cannot start leaves its batch to
/// the asking thread: no thread is asked for after the one refused, no task of the batch is
/// given to a thread that did start, each runs on the asking thread, and the others are ended
/// with it. The next batch asks again.
#[test]
fn a_thread_that_cannot_start_leaves_its_batch_to_the_asking_thread() {
    let here = std::thread::current().id();
    let mut kept: Kept = Kept::default();
    let mut asked = 0;
    let allowed = || {
        asked += 1;
        match asked {
            2 => Err(std::io::ErrorKind::WouldBlock.into()),
            _ => Ok(()),
        }
    };
    kept.grow(3, || None, allowed);
    let ran = Arc::new(Mutex::new(Vec::new()));
    kept.run(naming(4, &ran));
    assert_eq!(*ran.lock().unwrap(), vec![here; 4]);
    assert_eq!((given(&kept), asked), (0, 2));
    assert_eq!((kept.count(), kept.tally().read()), (0, [1, 1, 1]));
    kept.grow(3, || None, || Ok(()));
    assert_eq!((kept.count(), kept.tally().read()), (3, [4, 1, 1]));
    kept.run(naming(4, &ran));
    assert_eq!((given(&kept), ran.lock().unwrap().len()), (3, 8));
}

/// A start refused ahead of any batch is not forgotten: the threads that did start are ended
/// at once, no thread is asked for until a batch of two or more has run, that batch is the
/// asking thread's alone, and a lone task between does not stand for it.
#[test]
fn a_start_refused_ahead_of_a_batch_leaves_the_next_batch_to_the_asking_thread() {
    let here = std::thread::current().id();
    let mut kept: Kept = Kept::default();
    let asked = std::cell::Cell::new(0);
    let allowed = || {
        asked.set(asked.get() + 1);
        match asked.get() {
            3 => Err(std::io::ErrorKind::WouldBlock.into()),
            _ => Ok(()),
        }
    };
    kept.grow(MOST, || None, allowed);
    kept.whole();
    assert_eq!((kept.count(), kept.tally().read()), (0, [2, 2, 2]));
    let ran = Arc::new(Mutex::new(Vec::new()));
    for batch in [1, 3] {
        kept.grow(MOST, || None, allowed);
        assert_eq!((kept.count(), asked.get()), (0, 3), "a batch of {batch}");
        kept.run(naming(batch, &ran));
    }
    assert_eq!(*ran.lock().unwrap(), vec![here; 4]);
    kept.grow(MOST, || None, allowed);
    assert_eq!(
        (kept.count(), asked.get(), given(&kept)),
        (MOST, 3 + MOST, 0)
    );
}
