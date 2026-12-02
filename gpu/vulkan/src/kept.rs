//! The device's kept compile threads (LLP 1187 §9).
//!
//! A thread is made once, runs its warming task, and parks between batches. A batch's tasks
//! are run by those threads and by the thread that asked: it takes the first itself and then
//! every task no kept thread has begun, so no batch waits for a thread that is still starting
//! or warming. `run` returns when every task has ended, so no task outlives the call that
//! gave it. A task that panics ends alone: its thread goes on to the next. Threads are kept
//! whole or not at all, and a thread that cannot start leaves its batch to the asking thread:
//! no thread is asked for after it, the next batch of two or more tasks is run by the asking
//! thread alone, the threads that did start are ended with it at the latest, and the batch
//! after it asks again.
use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Condvar, Mutex},
    thread::JoinHandle,
    time::Instant,
};

/// One piece of a batch's work. It says for itself what it made; one that panics says
/// nothing.
pub(crate) type Task = Box<dyn FnOnce() + Send>;

/// The most threads a device keeps. With the asking thread, a batch of eight compiles at once.
pub(crate) const MOST: usize = 7;

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Task>,
    /// Tasks a kept thread has taken and not ended.
    running: usize,
    closed: bool,
    /// Threads that have left their loop since the end was asked for.
    gone: usize,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    /// Wakes a parked thread for a task, or for the end.
    work: Condvar,
    /// Wakes the asking thread when a kept thread's task ends, or the thread does.
    ended: Condvar,
    #[cfg(test)]
    tally: Arc<Tally>,
}

/// Threads made, threads that returned, and threads joined, over a device's life; the tasks
/// given to kept threads, which the asking thread may still take; and the times the parked
/// threads were woken for a batch.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Tally {
    pub made: std::sync::atomic::AtomicU64,
    pub returned: std::sync::atomic::AtomicU64,
    pub joined: std::sync::atomic::AtomicU64,
    pub given: std::sync::atomic::AtomicU64,
    pub woken: std::sync::atomic::AtomicU64,
}

#[cfg(test)]
impl Tally {
    /// Made, returned and joined.
    pub fn read(&self) -> [u64; 3] {
        [&self.made, &self.returned, &self.joined]
            .map(|count| count.load(std::sync::atomic::Ordering::Acquire))
    }
}

#[derive(Default)]
pub(crate) struct Kept {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
    /// A thread could not start, and no batch of two or more tasks has run since.
    short: bool,
    /// An end met its deadline with a thread still inside a task. The threads are asked for
    /// nothing, and none is made beside them, until an end sees each return.
    ending: bool,
}

/// Runs a task. One that panics has said nothing of what it made, and what it held is
/// released as it unwinds.
fn run(task: Task) {
    let _ = catch_unwind(AssertUnwindSafe(task));
}

/// A kept thread: its warming task, then each task that falls to it, until the end.
fn serve(shared: &Shared, warm: Option<Task>) {
    if let Some(warm) = warm {
        run(warm);
    }
    let mut queue = shared.queue.lock().unwrap();
    loop {
        if let Some(task) = queue.waiting.pop_front() {
            queue.running += 1;
            drop(queue);
            run(task);
            queue = shared.queue.lock().unwrap();
            queue.running -= 1;
            shared.ended.notify_all();
        } else if queue.closed {
            queue.gone += 1;
            shared.ended.notify_all();
            break;
        } else {
            queue = shared.work.wait(queue).unwrap();
        }
    }
    drop(queue);
    #[cfg(test)]
    shared
        .tally
        .returned
        .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
}

impl Kept {
    /// Threads kept now.
    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.threads.len()
    }

    /// Makes threads until `wanted` are kept, at most [`MOST`]. Each runs a task of `warm`
    /// before any other. `allowed` is asked before each start. After a thread it refuses, or
    /// the host does, none is asked for until a batch has been left to the asking thread.
    pub fn grow(
        &mut self,
        wanted: usize,
        mut warm: impl FnMut() -> Option<Task>,
        mut allowed: impl FnMut() -> std::io::Result<()>,
    ) {
        if self.short || self.ending && !self.end_by(Some(Instant::now())) {
            return;
        }
        for _ in self.threads.len()..wanted.min(MOST) {
            let shared = self.shared.clone();
            let task = warm();
            let thread = std::thread::Builder::new().name("exact-gpu-pipeline".into());
            let start = allowed();
            // A start refused before the host is asked is a test's, and no phone's.
            #[cfg(test)]
            if start.is_err() {
                crate::trace::injected();
            }
            match start.and_then(|()| thread.spawn(move || serve(&shared, task))) {
                Ok(thread) => {
                    self.threads.push(thread);
                    #[cfg(test)]
                    self.shared
                        .tally
                        .made
                        .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                }
                Err(_) => {
                    self.short = true;
                    return;
                }
            }
        }
    }

    /// Gives a batch's tasks beyond its first to the kept threads, and wakes them: where
    /// there are threads, and no thread that could not start has left the batch to the
    /// asking thread. It says whether any task was given.
    fn give(&mut self, tasks: &mut impl ExactSizeIterator<Item = Task>) -> bool {
        if tasks.len() == 0 {
            return false;
        }
        if self.short {
            self.end_by(Some(Instant::now() + crate::present::BOUND));
            self.short = false;
        }
        if self.ending || self.threads.is_empty() {
            return false;
        }
        #[cfg(test)]
        self.shared
            .tally
            .given
            .fetch_add(tasks.len() as u64, std::sync::atomic::Ordering::AcqRel);
        self.shared.queue.lock().unwrap().waiting.extend(tasks);
        #[cfg(test)]
        self.shared
            .tally
            .woken
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.shared.work.notify_all();
        true
    }

    /// Runs every task and returns when each has ended: the first here, and each other on a
    /// kept thread, or here where none has begun it. After a thread could not start, a batch
    /// of two or more is run here alone, and the threads that did start are ended. An empty
    /// batch and a lone task wake no thread.
    pub fn run(&mut self, tasks: Vec<Task>) {
        let mut tasks = tasks.into_iter();
        let Some(first) = tasks.next() else { return };
        let given = self.give(&mut tasks);
        run(first);
        tasks.for_each(run);
        if !given {
            return;
        }
        let mut queue = self.shared.queue.lock().unwrap();
        loop {
            if let Some(task) = queue.waiting.pop_front() {
                drop(queue);
                run(task);
                queue = self.shared.queue.lock().unwrap();
            } else if queue.running > 0 {
                queue = self.shared.ended.wait(queue).unwrap();
            } else {
                break;
            }
        }
    }

    /// Ends the threads: a task none has begun is dropped unrun, a task one is running ends
    /// first, and every thread is joined.
    pub fn end(&mut self) {
        self.end_by(None);
    }

    /// Ends the threads by a deadline, and says whether each was joined. A thread still
    /// inside a task at the deadline is left there, with its end asked for: nothing it can
    /// touch may be released until a later end has seen it return (LLP 1187 R2).
    pub fn end_by(&mut self, until: Option<Instant>) -> bool {
        let unrun = {
            let mut queue = self.shared.queue.lock().unwrap();
            queue.closed = true;
            std::mem::take(&mut queue.waiting)
        };
        drop(unrun);
        self.shared.work.notify_all();
        let mut queue = self.shared.queue.lock().unwrap();
        while queue.gone < self.threads.len() {
            let Some(until) = until else {
                queue = self.shared.ended.wait(queue).unwrap();
                continue;
            };
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                self.ending = true;
                return false;
            }
            queue = self.shared.ended.wait_timeout(queue, left).unwrap().0;
        }
        (queue.gone, queue.closed) = (0, false);
        drop(queue);
        for thread in self.threads.drain(..) {
            let _joined = thread.join();
            #[cfg(test)]
            self.shared
                .tally
                .joined
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        }
        self.ending = false;
        true
    }

    /// Ends the threads where one could not start, ahead of the batch that is left to the
    /// asking thread, so none is kept short.
    pub fn whole(&mut self) {
        if self.short {
            self.end_by(Some(Instant::now() + crate::present::BOUND));
        }
    }

    /// Gives tasks to the kept threads and returns at once, as no batch does: a test's way to
    /// leave tasks waiting and running.
    #[cfg(test)]
    pub fn leave(&mut self, tasks: Vec<Task>) {
        assert!(
            self.give(&mut tasks.into_iter()),
            "no kept thread to leave a task with"
        );
    }

    #[cfg(test)]
    pub fn tally(&self) -> Arc<Tally> {
        self.shared.tally.clone()
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(test)]
#[path = "../tests/support/kept_tests.rs"]
mod tests;
