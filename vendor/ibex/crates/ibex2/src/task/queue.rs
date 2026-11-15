/// A completed unit of off-thread work, waiting to be delivered to the engine.
#[derive(Debug)]
pub struct Completion {
    pub task_id: u64,
    pub result: Result<HostValue, HostError>,
}

/// Where a runtime's time comes from (LLP 0071 D3).
enum ClockSource {
    /// Milliseconds since the runtime started.
    Instant,
    /// The caller's clock, in milliseconds.
    Caller(Arc<dyn Fn() -> f64 + Send + Sync>),
}

/// The largest clock reading accepted, in milliseconds: 2^53, the largest
/// integer an `f64` holds exactly. Its microseconds fit a `u64`.
const MAX_CLOCK_MS: f64 = 9_007_199_254_740_992.0;

/// `set_clock` was refused: something had already read this runtime's time,
/// or a clock was already set (LLP 0071 D3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockSealed;

impl std::fmt::Display for ClockSealed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "the runtime's clock is set at its first read; set it before anything reads time",
        )
    }
}

impl std::error::Error for ClockSealed {}

/// One admitted host task.
///
/// LLP 0058.000.000 §8: Rust owns **one** sequence-numbered FIFO of admitted
/// host tasks, *including timer deliveries and async settlements*. Two queues
/// drained by different rules cannot state a single order between a timer and a
/// settlement, which is what an application observes.
#[derive(Debug)]
pub enum HostTask {
    /// An off-thread operation settled.
    Settlement(Completion),
    /// A timer came due and was admitted.
    Timer { handle: u64 },
    /// A subscribed host source published one event.
    Event {
        subscription: u64,
        payload: HostValue,
    },
}

/// A task together with its position in this runtime's admission order.
#[derive(Debug)]
pub struct AdmittedTask {
    pub sequence: u64,
    pub task: HostTask,
}

/// Completions waiting for **one** runtime.
///
/// Per-runtime, not process-global. A shared queue lets two runtimes in the
/// same process take each other's completions, and their task ids collide
/// because each numbers its own tasks from 1. That is not a theoretical
/// concern — it showed up the moment two runtimes existed at once.
pub struct CompletionQueue {
    ready: Mutex<ReadyState>,
    /// Lets an embedder block until there is something to pump instead of
    /// spinning. A runtime that polls in a loop burns a core to do nothing,
    /// which is the default failure mode of this design.
    signal: Condvar,
    wake: Mutex<WakeState>,
    wake_drained: Condvar,
}

#[derive(Debug, Default)]
struct ReadyState {
    next_sequence: u64,
    tasks: VecDeque<AdmittedTask>,
    closed: bool,
}

#[derive(Default)]
struct WakeState {
    callback: Option<Arc<dyn Fn() + Send + Sync>>,
    wake_pending: bool,
    invoking: bool,
    closed: bool,
}

// @ref LLP 0068 — re-entrant shutdown recognizes the queue's sole wake invoker
thread_local! {
    /// Queue identities whose wake callbacks this thread is invoking. A wake
    /// may synchronously admit work on another queue, so this remains a stack.
    static CLAIMED_WAKES: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

struct ClaimedWake {
    queue: usize,
}

impl ClaimedWake {
    fn new(queue: &CompletionQueue) -> Self {
        let queue = std::ptr::from_ref(queue) as usize;
        CLAIMED_WAKES.with(|claimed| claimed.borrow_mut().push(queue));
        Self { queue }
    }
}

impl Drop for ClaimedWake {
    fn drop(&mut self) {
        CLAIMED_WAKES.with(|claimed| {
            let popped = claimed.borrow_mut().pop();
            debug_assert_eq!(popped, Some(self.queue));
        });
    }
}

impl Default for CompletionQueue {
    fn default() -> Self {
        Self {
            ready: Mutex::default(),
            signal: Condvar::new(),
            wake: Mutex::default(),
            wake_drained: Condvar::new(),
        }
    }
}

impl std::fmt::Debug for CompletionQueue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompletionQueue")
            .field("ready", &self.ready.lock().map(|ready| ready.tasks.len()))
            .finish_non_exhaustive()
    }
}

impl CompletionQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Schedule the caller's executor when a task arrives. Notifications are
    /// edge-triggered and coalesced: at most one callback runs for this queue,
    /// and admissions during it request one more invocation after it returns.
    /// A coalescing publisher returns without invoking or waiting for it.
    ///
    /// The callback runs on a publishing thread, without queue locks. It must
    /// only schedule the owner thread and return: it must not enter JSI or wait
    /// for owner-thread work. A callback already in flight may finish after
    /// replacement. Releasing the last owner from the callback itself is safe.
    /// Releasing it from another thread while holding a lock that the in-flight
    /// callback needs is unsupported ordinary lock ordering: shutdown waits for
    /// that callback, so the caller must release the lock first.
    pub fn set_wake(&self, wake: Option<Arc<dyn Fn() + Send + Sync>>) {
        let mut state = self.wake.lock().expect("completion wake poisoned");
        if !state.closed {
            state.callback = wake;
        }
    }

    /// Permanently remove the owner callback and wait for the sole invocation,
    /// if any. The invoking thread returns immediately when closure is
    /// re-entrant. Returning is the barrier: no later completion can call into
    /// an executor whose owner has gone away.
    fn close_wake(&self) {
        {
            let mut ready = self.ready.lock().expect("completion queue poisoned");
            ready.closed = true;
        }
        self.signal.notify_all();
        let queue = std::ptr::from_ref(self) as usize;
        let invoking_here = CLAIMED_WAKES.with(|claimed| claimed.borrow().contains(&queue));
        let mut state = self.wake.lock().expect("completion wake poisoned");
        state.closed = true;
        state.callback = None;
        state.wake_pending = false;
        // A wake may release the last owner itself. Its own invocation cannot
        // return before this call, so it leaves the invocation flag for the
        // outer loop to retire. Every other thread waits for that one invoker.
        if invoking_here {
            return;
        }
        while state.invoking {
            state = self
                .wake_drained
                .wait(state)
                .expect("completion wake poisoned");
        }
    }

    /// Publish a settlement. Callable from any thread.
    pub fn complete(&self, task_id: u64, result: Result<HostValue, HostError>) {
        self.admit(HostTask::Settlement(Completion { task_id, result }));
    }

    /// Admit a task to the FIFO. Order of admission is the order of delivery.
    pub fn admit(&self, task: HostTask) {
        if !self.enqueue(task) {
            return;
        }
        self.notify_admission();
    }

    /// Insert without notifying the embedder. Event publication uses this
    /// while holding its subscription registry lock, then wakes only after
    /// releasing that lock.
    fn enqueue(&self, task: HostTask) -> bool {
        let mut ready = self.ready.lock().expect("completion queue poisoned");
        // Queue closure and insertion share this lock. A result offered
        // after closure is dropped here, including any owned payload.
        // @ref LLP 0058.000.000 — late worker results cannot publish after Closing
        if ready.closed {
            return false;
        }
        let sequence = ready.next_sequence;
        ready.next_sequence = ready
            .next_sequence
            .checked_add(1)
            .expect("host-task admission sequence overflow");
        ready.tasks.push_back(AdmittedTask { sequence, task });
        true
    }

    fn notify_admission(&self) {
        self.signal.notify_all();
        let invoke = {
            let mut state = self.wake.lock().expect("completion wake poisoned");
            if state.closed {
                false
            } else {
                state.wake_pending = true;
                if state.invoking || state.callback.is_none() {
                    false
                } else {
                    state.invoking = true;
                    true
                }
            }
        };
        if invoke {
            self.invoke_wake();
        }
    }

    /// Run the queue's one coalescing wake loop. The caller has changed
    /// `invoking` from false to true under the wake lock.
    fn invoke_wake(&self) {
        let _claimed = ClaimedWake::new(self);
        loop {
            let wake = {
                let mut state = self.wake.lock().expect("completion wake poisoned");
                if state.closed || !state.wake_pending || state.callback.is_none() {
                    state.invoking = false;
                    self.wake_drained.notify_all();
                    return;
                }
                state.wake_pending = false;
                state.callback.clone().expect("callback checked above")
            };
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| wake()));
            if let Err(payload) = outcome {
                let mut state = self.wake.lock().expect("completion wake poisoned");
                state.invoking = false;
                self.wake_drained.notify_all();
                drop(state);
                std::panic::resume_unwind(payload);
            }
        }
    }

    /// Take the next admitted task, if any. Called on the JavaScript thread.
    ///
    /// FIFO across BOTH kinds: a timer admitted before a settlement runs before
    /// it. The order an application observes is the order things became ready,
    /// not an artifact of which queue the driver happened to look at first.
    pub fn take(&self) -> Option<HostTask> {
        self.take_sequenced().map(|admitted| admitted.task)
    }

    /// Take the next task together with its monotonically assigned admission
    /// sequence. Engines normally need only [`Self::take`]; ordering tests and
    /// diagnostic consumers use this form to prove all source kinds share the
    /// same counter.
    pub fn take_sequenced(&self) -> Option<AdmittedTask> {
        self.ready
            .lock()
            .expect("completion queue poisoned")
            .tasks
            .pop_front()
    }

    /// Remove events for a subscription which have not been reserved yet.
    fn cancel_events(&self, subscription: u64) {
        self.ready
            .lock()
            .expect("completion queue poisoned")
            .tasks
            .retain(|admitted| {
                !matches!(
                    admitted.task,
                    HostTask::Event {
                        subscription: current,
                       ..
                    } if current == subscription
                )
            });
    }

    /// Drop every unreserved event while preserving settlements and timers.
    fn cancel_all_events(&self) {
        self.ready
            .lock()
            .expect("completion queue poisoned")
            .tasks
            .retain(|admitted| !matches!(admitted.task, HostTask::Event { .. }));
    }

    pub fn len(&self) -> usize {
        self.ready
            .lock()
            .expect("completion queue poisoned")
            .tasks
            .len()
    }

    /// Block until at least one completion is ready, or the timeout elapses.
    ///
    /// This is what the Condvar is for. An embedder that polls in a loop burns
    /// a core to do nothing; one that blocks here wakes exactly when there is
    /// work. Returns whether anything is ready.
    pub fn wait(&self, timeout: std::time::Duration) -> bool {
        let ready = self.ready.lock().expect("completion queue poisoned");
        if !ready.tasks.is_empty() {
            return true;
        }
        let (ready, _) = self
            .signal
            .wait_timeout(ready, timeout)
            .expect("completion queue poisoned");
        !ready.tasks.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
