//! Display pacing and recovery in the executor's monotonic time domain.
use exact_gpu_device::{Device, SubmissionId};
use std::{
    num::NonZeroU32,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::SeqCst},
        Arc, OnceLock,
    },
    thread,
};

/// The executor owns the update source, the reply schedule and each device generation.
pub trait FrameExecutor<D: Device> {
    /// Dropping the binding releases the update, including when no present used it.
    type Binding;
    /// An idle source parks until the wake or absolute deadline. An active source also
    /// returns Rest after its update bound. A pre-existing wake wins before parking.
    fn wait(
        &mut self,
        wake: &NoticeWake,
        deadline: Option<u64>,
        bound_ns: u64,
    ) -> Result<Wait<Self::Binding>, String>;
    fn updates(&mut self, enabled: bool) -> Result<(), String>;
    /// Absolute time for the next device poll, including upload faults. None promises a wake.
    fn poll_by(&self, d: &D) -> Option<u64>;
    /// Absolute time by which polling must answer this presentation.
    fn expires(&self, d: &D, id: SubmissionId, began: u64) -> u64;
    fn visible(&mut self, d: &mut D, shown: bool) -> Result<(), String>;
    fn rate(&mut self, d: &mut D, hz: NonZeroU32) -> Result<(), String>;
    fn register(&mut self, d: &mut D, bundle: &[u8]) -> Result<(), String>;
    /// Recover in place or open a replacement at this generation, ready for attachment.
    fn recover(&mut self, old: Option<D>, generation: u32) -> Result<D, String>;
}

pub enum Wait<B> {
    Update {
        target: u64,
        period: u64,
        kind: TargetKind,
        binding: B,
    },
    Wake,
    Deadline,
    Rest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    Display,
    Forecast,
}
#[derive(Default)]
struct Signal {
    thread: OnceLock<thread::Thread>,
    interrupt_wait: Option<Box<dyn Fn() + Send + Sync>>,
    epoch: AtomicU64,
    feedback: AtomicBool,
}
impl Signal {
    fn signal(&self) {
        self.epoch.fetch_add(1, SeqCst);
        if let Some(interrupt) = &self.interrupt_wait {
            interrupt();
        }
        if let Some(t) = self.thread.get() {
            t.unpark();
        }
    }
}
/// Pacing callbacks may unpark the frame thread. Device completions also request a poll.
/// The sequence check covers a post immediately before entering an update wait.
#[derive(Clone, Default)]
pub struct NoticeWake {
    shared: Arc<Signal>,
    observed: u64,
}
impl NoticeWake {
    pub fn interrupted(&self) -> bool {
        self.shared.epoch.load(SeqCst) != self.observed
    }
    pub fn frame_thread(&self) -> thread::Thread {
        self.shared.thread.get().expect("mounted thread").clone()
    }
    pub fn replies_ready(&self) {
        self.shared.feedback.store(true, SeqCst);
        self.shared.signal();
    }

    /// Add a latched, nonblocking signal for an executor-owned wait primitive.
    pub fn with_signal(interrupt: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            shared: Arc::new(Signal {
                interrupt_wait: Some(Box::new(interrupt)),
                ..Signal::default()
            }),
            observed: 0,
        }
    }
    /// Bind the frame thread once before the first wait.
    pub fn bind(&self) {
        self.shared
            .thread
            .set(thread::current())
            .expect("new frame thread");
    }
    /// Snapshot the sequence before checking pending work and entering the wait.
    pub fn arm(&self) -> Self {
        Self {
            shared: self.shared.clone(),
            observed: self.shared.epoch.load(SeqCst),
        }
    }
    /// Consume a reply notification on the frame thread.
    pub fn take_feedback(&self) -> bool {
        self.shared.feedback.swap(false, SeqCst)
    }
    /// Publish a wake after posting work to the frame thread.
    pub fn signal(&self) {
        self.shared.signal();
    }
}
