use crate::input::{Input, Inputs, Posted, INPUT_CAPACITY};
use crate::RawViewFacts;
use arc_swap::{ArcSwap, ArcSwapOption};
use std::cmp::Ordering as Order;
use std::collections::VecDeque;
use std::ops::ControlFlow::{Break, Continue};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

pub const LIFECYCLE_CAPACITY: usize = 64;
pub const WINDOW_WAIT_BOUND: Duration = Duration::from_secs(1);
const ACTIVITY_OPTIMISTIC_ATTEMPTS: usize = 3;
// At most the Activity, frame, and one background writer can help. A
// pre-offer writer excludes itself from helping on the first base and can
// replace that base once, leaving at most two plus three fallback attempts.
#[cfg(test)]
const ACTIVITY_ATTEMPT_BOUND: usize = ACTIVITY_OPTIMISTIC_ATTEMPTS + 2 + 3;
#[cfg(any(target_os = "linux", target_os = "android"))]
mod diagnostics;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) use diagnostics::Diagnostic;

mod lifecycle;
use lifecycle::{AppliedLifecycle, Edge, LifecycleInbox};
mod publication;
use publication::{ActivityReceipt, PendingActivity};
mod windows;
use windows::{Offer, Windows};

type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowRefusal {
    Closed,
    Capacity,
}

#[derive(Clone, Debug)]
pub struct WindowId {
    // Issued IDs keep the crossing's identity allocated even after teardown.
    crossing: Arc<()>,
    sequence: u64,
    end: Arc<WindowEnd>,
}

impl WindowId {
    pub(crate) fn completed(&self) -> bool {
        self.end.completed()
    }
}

impl Eq for WindowId {}

impl PartialEq for WindowId {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.crossing, &other.crossing) && self.sequence == other.sequence
    }
}

impl Ord for WindowId {
    fn cmp(&self, other: &Self) -> Order {
        Arc::as_ptr(&self.crossing)
            .cmp(&Arc::as_ptr(&other.crossing))
            .then(self.sequence.cmp(&other.sequence))
    }
}

impl PartialOrd for WindowId {
    fn partial_cmp(&self, other: &Self) -> Option<Order> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitOutcome {
    Completed,
    TimedOut,
    UnknownWindow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lifecycle {
    Start,
    Stop,
    Pause,
    Resume,
    Destroy,
    WindowFocus(bool),
    TrimMemory(i32),
    /// Raw Android NDK thermal status.
    Thermal(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StampedLifecycle {
    pub edge: Lifecycle,
    /// Wall time, for lifecycle effects such as saving.
    pub at_ns: u64,
    /// `CLOCK_MONOTONIC` time, the clock of input stamps, for ordering the
    /// edge among inputs.
    pub input_ns: u64,
}

#[derive(Debug, Default)]
struct WindowEnd {
    // The holder publishes directly, independently of the crossing snapshot.
    requested: ArcSwapOption<u64>,
    completed: ArcSwapOption<Instant>,
    waiter: ArcSwapOption<Thread>,
    timed_out: AtomicBool,
}

impl WindowEnd {
    fn request(&self, stamp: u64) {
        if self.requested.load().is_none() {
            self.requested
                .compare_and_swap(&None::<Arc<u64>>, Some(Arc::new(stamp)));
        }
    }

    fn completed(&self) -> bool {
        self.completed.load().is_some()
    }

    fn complete(&self) {
        self.completed
            .compare_and_swap(&None::<Arc<Instant>>, Some(Arc::new(Instant::now())));
        if let Some(waiter) = self.waiter.swap(None) {
            waiter.unpark();
        }
    }

    // One holder thread waits for this window. Register before checking the
    // latch, so either the check sees completion or unpark wakes the wait.
    fn wait(&self, deadline: Instant) -> bool {
        self.waiter.store(Some(Arc::new(thread::current())));
        while !self.completed() {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            thread::park_timeout(remaining);
        }
        self.waiter.store(None);
        self.completed
            .load()
            .as_ref()
            .is_some_and(|at| **at <= deadline)
    }
}

/// Once drained, keep this owner on the frame thread through detach. Dropping
/// it releases the window before answering its holder.
pub struct Window<W: Send + 'static> {
    id: WindowId,
    opened_at_ns: u64,
    owner: Option<W>,
    shared: Arc<Shared<W>>,
}

impl<W: Send + 'static> Window<W> {
    pub fn id(&self) -> WindowId {
        self.id.clone()
    }

    /// Wall time of the holder's creation callback.
    pub fn opened_at_ns(&self) -> u64 {
        self.opened_at_ns
    }

    pub fn owner(&self) -> &W {
        self.owner.as_ref().unwrap()
    }

    pub fn end_requested(&self) -> bool {
        self.requested().is_some()
    }

    /// Wall time of the first callback to request this window's end, if any.
    pub fn end_requested_at_ns(&self) -> Option<u64> {
        self.requested().flatten()
    }
}

impl<W: Send + 'static> Window<W> {
    fn requested(&self) -> Option<Option<u64>> {
        self.shared
            .state
            .load()
            .windows
            .requested(&self.id)
            .or_else(|| self.id.end.requested.load().as_deref().copied().map(Some))
    }
}

impl<W: Send + 'static> Drop for Window<W> {
    fn drop(&mut self) {
        drop(self.owner.take());
        self.id.end.complete();
        self.shared.update(|state| state.windows.complete(&self.id));
    }
}

struct State<W> {
    windows: Windows<W>,
    inbox: LifecycleInbox,
    lifecycle: AppliedLifecycle,
    activity_receipt: Option<Arc<ActivityReceipt>>,
    // Focus edges that await input space, bounded by the lifecycle FIFO.
    deferred_focus: Arc<VecDeque<(bool, u64, u64)>>,
    loss_waits: bool,
    save_suffix: Option<usize>,
    lifecycle_overflow: usize,
    resumed: bool,
    window_focused: bool,
    #[cfg(any(target_os = "android", all(test, target_os = "linux")))]
    product_claimed: bool,
    inputs: Arc<Inputs>,
}

impl<W> Default for State<W> {
    fn default() -> Self {
        Self {
            windows: Windows::default(),
            inbox: LifecycleInbox::default(),
            lifecycle: AppliedLifecycle::default(),
            activity_receipt: None,
            deferred_focus: Arc::default(),
            loss_waits: false,
            save_suffix: None,
            lifecycle_overflow: 0,
            resumed: false,
            window_focused: false,
            #[cfg(any(target_os = "android", all(test, target_os = "linux")))]
            product_claimed: false,
            inputs: Arc::default(),
        }
    }
}

impl<W> Clone for State<W> {
    fn clone(&self) -> Self {
        Self {
            windows: self.windows.clone(),
            inbox: self.inbox.clone(),
            lifecycle: self.lifecycle.clone(),
            activity_receipt: self.activity_receipt.clone(),
            deferred_focus: self.deferred_focus.clone(),
            inputs: self.inputs.clone(),
            ..*self
        }
    }
}

#[cfg(test)]
type StateHook<W> = Box<dyn Fn(&State<W>) + Send + Sync>;

pub(crate) struct Shared<W: Send + 'static> {
    state: ArcSwap<State<W>>,
    wake: RwLock<Option<Wake>>,
    activity_offer: ArcSwapOption<PendingActivity<W>>,
    activity_waking: ArcSwapOption<PendingActivity<W>>,
    #[cfg(test)]
    before_helper_exchange: std::sync::OnceLock<StateHook<W>>,
    window_timeouts: AtomicUsize,
    bound: Duration,
    identity: Arc<()>,
    #[cfg(test)]
    admission_attempts: AtomicUsize,
    #[cfg(test)]
    lifecycle_visits: AtomicUsize,
    #[cfg(test)]
    drain_visits: AtomicUsize,
    #[cfg(test)]
    exchanges: AtomicUsize,
}

pub(crate) struct MainSide<W: Send + 'static> {
    shared: Arc<Shared<W>>,
    background: Mutex<()>,
    #[cfg(any(target_os = "linux", target_os = "android"))]
    diagnostics: Option<diagnostics::Worker>,
}

pub struct ShellCrossing<W: Send + 'static>(Arc<Shared<W>>);
/// One Activity thread publishes windows, facts, input and lifecycle.
/// Thermal status may also arrive on the platform's listener thread.
pub struct MainHandle<W: Send + 'static>(pub(crate) Arc<MainSide<W>>);
pub struct FrameHandle<W: Send + 'static>(Arc<Shared<W>>);

pub struct Batch<W: Send + 'static> {
    pub window: Option<Window<W>>,
    pub facts: Option<(WindowId, RawViewFacts)>,
    pub lifecycle: VecDeque<StampedLifecycle>,
    /// Refused lifecycle edges make the sequence incomplete. End the mount
    /// and create a new crossing if this count is nonzero.
    pub lifecycle_overflow: usize,
    pub inputs: VecDeque<Input>,
}

impl<W: Send + 'static> Default for ShellCrossing<W> {
    fn default() -> Self {
        Self::new()
    }
}

impl<W: Send + 'static> ShellCrossing<W> {
    pub fn new() -> Self {
        Self::with_bound(WINDOW_WAIT_BOUND)
    }

    pub fn with_bound(bound: Duration) -> Self {
        Self(Arc::new(Shared {
            bound: bound.min(WINDOW_WAIT_BOUND),
            identity: Arc::new(()),
            state: ArcSwap::from_pointee(State::default()),
            #[cfg(test)]
            admission_attempts: AtomicUsize::new(0),
            #[cfg(test)]
            lifecycle_visits: AtomicUsize::new(0),
            #[cfg(test)]
            drain_visits: AtomicUsize::new(0),
            #[cfg(test)]
            exchanges: AtomicUsize::new(0),
            wake: RwLock::default(),
            activity_offer: ArcSwapOption::empty(),
            activity_waking: ArcSwapOption::empty(),
            #[cfg(test)]
            before_helper_exchange: std::sync::OnceLock::new(),
            window_timeouts: AtomicUsize::new(0),
        }))
    }

    pub fn split(self) -> (MainHandle<W>, FrameHandle<W>) {
        let main = MainHandle(Arc::new(MainSide {
            shared: self.0.clone(),
            background: Mutex::new(()),
            #[cfg(any(target_os = "linux", target_os = "android"))]
            diagnostics: diagnostics::Worker::stderr(),
        }));
        (main, FrameHandle(self.0))
    }
}

impl<W: Send + 'static> Shared<W> {
    #[cfg(test)]
    fn edit<T>(&self, change: impl FnOnce(&mut State<W>) -> T) -> T {
        let mut state = (**self.state.load()).clone();
        let result = change(&mut state);
        self.state.store(Arc::new(state));
        result
    }

    fn post<T: Clone + Send + Sync + 'static>(
        &self,
        change: impl Fn(&Self, &mut State<W>) -> (T, bool) + Send + Sync + 'static,
    ) -> T {
        self.activity_update(move |shared, state| Continue(change(shared, state)))
    }

    fn signal(&self) {
        let wake = self.wake.try_read().ok().and_then(|wake| wake.clone());
        if let Some(wake) = wake {
            wake();
        }
    }
    fn apply_lifecycle(&self, state: &mut State<W>) {
        if state.inbox.pending() {
            let mut inbox = std::mem::take(&mut state.inbox);
            let overflow = inbox.take(|edge| {
                #[cfg(test)]
                self.lifecycle_visits.fetch_add(1, Ordering::Relaxed);
                state.apply_edge(edge);
            });
            state.inbox = inbox;
            state.lifecycle_overflow = state.lifecycle_overflow.saturating_add(overflow);
        }
    }
}

impl<W: Send + 'static> State<W> {
    fn post_lifecycle(&mut self, edge: Lifecycle, at_ns: u64, input_ns: u64) -> (bool, bool) {
        let (accepted, posted) = self.inbox.post(edge, at_ns, input_ns);
        if accepted && edge == Lifecycle::Destroy {
            self.windows.end_all(Some(at_ns));
        }
        (accepted, posted)
    }

    fn admit_window(&mut self, at_ns: u64, input_ns: u64) -> Result<(), WindowRefusal> {
        if self.inbox.closed {
            return Err(WindowRefusal::Closed);
        }
        if self.windows.full() {
            // The frame has not disposed of enough owners. Close this crossing
            // and let any late frame release the owners it already received.
            self.post_lifecycle(Lifecycle::Destroy, at_ns, input_ns);
            return Err(WindowRefusal::Capacity);
        }
        Ok(())
    }

    fn can_drain(&self) -> bool {
        self.inbox.pending()
            || !self.lifecycle.is_empty()
            || self.lifecycle_overflow != 0
            || self.inputs.pending()
            || self.windows.can_drain()
    }

    fn apply_edge(&mut self, &Edge { stamp, accepted }: &Edge) {
        let input_ns = stamp.input_ns;
        let was_focused = self.resumed && self.window_focused;
        match stamp.edge {
            Lifecycle::Resume if accepted => self.resumed = true,
            Lifecycle::Pause => self.resumed = false,
            Lifecycle::WindowFocus(focused) if accepted || !focused => {
                self.window_focused = focused;
            }
            Lifecycle::Destroy => {
                self.resumed = false;
            }
            _ => {}
        }
        let focused = self.resumed && self.window_focused;
        if focused != was_focused {
            let deferred = !self.deferred_focus.is_empty()
                || !Arc::make_mut(&mut self.inputs).focus(focused, input_ns, stamp.at_ns);
            if deferred {
                debug_assert!(self.deferred_focus.len() < LIFECYCLE_CAPACITY);
                Arc::make_mut(&mut self.deferred_focus).push_back((focused, input_ns, stamp.at_ns));
            }
            if !focused {
                self.loss_waits = deferred || self.inputs.len() > INPUT_CAPACITY;
            }
        }
        if accepted {
            if self.loss_waits
                && matches!(
                    stamp.edge,
                    Lifecycle::Pause | Lifecycle::Stop | Lifecycle::Destroy
                )
            {
                self.save_suffix.get_or_insert(self.lifecycle.len());
            }
            self.lifecycle.push(stamp);
        }
    }
}

impl<W: Send + 'static> MainHandle<W> {
    pub fn open_window(
        &self,
        owner: W,
        facts: RawViewFacts,
        wall_ns: u64,
        monotonic_ns: u64,
    ) -> Option<WindowId> {
        facts.derive()?;
        let shared = &self.0.shared;
        let offer = Offer::new(owner);
        shared.post(move |shared, state| {
            if let Err(refusal) = state.admit_window(wall_ns, monotonic_ns) {
                return (None, refusal == WindowRefusal::Capacity);
            }
            let id = state.windows.open(&shared.identity, &offer, wall_ns, facts);
            let posted = id.is_some();
            (id, posted)
        })
    }

    pub(crate) fn stage_window(
        &self,
        owner: W,
        at_ns: u64,
        input_ns: u64,
    ) -> Result<WindowId, WindowRefusal> {
        let shared = &self.0.shared;
        let offer = Offer::new(owner);
        shared.post(move |shared, state| {
            if let Err(refusal) = state.admit_window(at_ns, input_ns) {
                let wake = refusal == WindowRefusal::Capacity;
                return (Err(refusal), wake);
            }
            let (id, wake) = state.windows.stage(&shared.identity, &offer, at_ns);
            (id.ok_or(WindowRefusal::Closed), wake)
        })
    }

    pub(crate) fn publish_window(&self, id: &WindowId, facts: RawViewFacts, at_ns: u64) -> bool {
        if facts.derive().is_none() {
            return false;
        }
        let id = id.clone();
        self.0.shared.activity_update(move |_, state| {
            if !state.inbox.closed && state.windows.publish_staged(&id, facts, at_ns) {
                Continue((true, true))
            } else {
                Break(false)
            }
        })
    }

    pub fn update_facts(&self, id: &WindowId, facts: RawViewFacts) -> bool {
        if !Arc::ptr_eq(&self.0.shared.identity, &id.crossing) || facts.derive().is_none() {
            return false;
        }
        let id = id.clone();
        self.0.shared.activity_update(move |_, state| {
            if state.inbox.closed {
                return Break(false);
            }
            let (accepted, changed) = state.windows.update(&id, facts);
            if changed {
                Continue((accepted, true))
            } else {
                Break(accepted)
            }
        })
    }

    pub(crate) fn invalidate_facts(&self, id: &WindowId) {
        if Arc::ptr_eq(&self.0.shared.identity, &id.crossing) {
            let id = id.clone();
            self.0.shared.activity_update(move |_, state| {
                if state.windows.invalidate(&id) {
                    Continue(((), false))
                } else {
                    Break(())
                }
            });
        }
    }

    pub(crate) fn update_input_density(&self, density: f32) {
        if density.is_finite() && density > 0.0 {
            self.0.shared.activity_update(move |_, state| {
                if state.inbox.closed || state.windows.density == Some(density) {
                    return Break(());
                }
                state.windows.density = Some(density);
                Continue(((), false))
            });
        }
    }

    pub fn surface_destroyed(&self, id: &WindowId, at_ns: u64) -> WaitOutcome {
        let shared = &self.0.shared;
        let deadline = Instant::now() + shared.bound;
        if !Arc::ptr_eq(&shared.identity, &id.crossing) {
            return WaitOutcome::UnknownWindow;
        }
        if !id.end.completed() {
            id.end.request(at_ns);
            shared.signal();
        }
        if id.end.wait(deadline) {
            return WaitOutcome::Completed;
        }
        if !id.end.timed_out.swap(true, Ordering::Relaxed) {
            shared.window_timeouts.fetch_add(1, Ordering::Relaxed);
            #[cfg(any(target_os = "linux", target_os = "android"))]
            self.diagnostic(Diagnostic::WindowTimeout(id.sequence));
        }
        WaitOutcome::TimedOut
    }

    #[cfg(test)]
    pub(crate) fn snapshot_exchanges(&self) -> usize {
        self.0.shared.exchanges.load(Ordering::Relaxed)
    }

    pub fn window_timeouts(&self) -> usize {
        self.0.shared.window_timeouts.load(Ordering::Relaxed)
    }

    /// Keep a slot for Destroy. Refuse other edges when only that slot
    /// remains. Report refusals once the batch can also deliver pending focus loss.
    pub fn lifecycle(&self, edge: Lifecycle, at_ns: u64, input_ns: u64) -> bool {
        self.lifecycle_with(
            edge,
            at_ns,
            input_ns,
            ACTIVITY_OPTIMISTIC_ATTEMPTS,
            || {},
            || {},
        )
    }

    fn lifecycle_with(
        &self,
        edge: Lifecycle,
        at_ns: u64,
        input_ns: u64,
        attempts: usize,
        before_exchange: impl Fn(),
        published: impl FnOnce(),
    ) -> bool {
        let shared = &self.0.shared;
        if matches!(edge, Lifecycle::Thermal(_)) {
            return self.background_lifecycle(edge, at_ns, input_ns);
        }
        shared.activity_update_with(
            attempts,
            before_exchange,
            published,
            move |_shared, state| {
                #[cfg(test)]
                _shared.admission_attempts.fetch_add(1, Ordering::Relaxed);
                let (accepted, posted) = state.post_lifecycle(edge, at_ns, input_ns);
                if posted {
                    Continue((accepted, true))
                } else {
                    Break(accepted)
                }
            },
        )
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.0.shared.state.load().inbox.closed
    }

    #[cfg(any(target_os = "android", all(test, target_os = "linux")))]
    pub(crate) fn claim_product_start(&self, entered: impl FnOnce()) -> bool {
        // Destroy and the startup claim exchange the same snapshot. If the
        // claim wins, a later Destroy remains queued for the new consumer.
        let _writer = self.0.background.lock().unwrap();
        self.0.shared.update_after_snapshot(entered, |state| {
            if state.inbox.closed || state.product_claimed {
                return Break(false);
            }
            state.product_claimed = true;
            Continue(true)
        })
    }

    /// The count of listener statuses and the newest one, when the crossing
    /// published it. A refused status leaves no reading.
    #[cfg(any(target_os = "android", all(test, target_os = "linux")))]
    pub(crate) fn thermal_reading(&self) -> (u64, Option<i32>) {
        let inbox = &self.0.shared.state.load().inbox;
        (inbox.thermal_revision, inbox.thermal_callback)
    }

    #[cfg(any(target_os = "android", all(test, target_os = "linux")))]
    pub(crate) fn initial_thermal(
        &self,
        revision: u64,
        status: i32,
        at_ns: u64,
        input_ns: u64,
    ) -> Option<bool> {
        self.post_background(Lifecycle::Thermal(status), at_ns, input_ns, Some(revision))
    }

    pub(crate) fn background_lifecycle(&self, edge: Lifecycle, at_ns: u64, input_ns: u64) -> bool {
        self.post_background(edge, at_ns, input_ns, None).unwrap()
    }

    fn post_background(
        &self,
        edge: Lifecycle,
        at_ns: u64,
        input_ns: u64,
        read_revision: Option<u64>,
    ) -> Option<bool> {
        let shared = &self.0.shared;
        let writer = self.0.background.lock().unwrap();
        let (accepted, posted) = shared.update_after_snapshot(
            || {},
            |state| {
                #[cfg(test)]
                shared.admission_attempts.fetch_add(1, Ordering::Relaxed);
                if let Some(revision) = read_revision {
                    if revision != state.inbox.thermal_revision {
                        return Break((None, false));
                    }
                    if state.inbox.thermal_callback.map(Lifecycle::Thermal) == Some(edge) {
                        return Break((Some(true), false));
                    }
                }
                let (accepted, posted) = state.post_lifecycle(edge, at_ns, input_ns);
                if posted && read_revision.is_none() {
                    if let Lifecycle::Thermal(status) = edge {
                        state.inbox.thermal_revision += 1;
                        state.inbox.thermal_callback = accepted.then_some(status);
                    }
                }
                if posted {
                    Continue((Some(accepted), true))
                } else {
                    Break((Some(accepted), false))
                }
            },
        );
        drop(writer);
        if posted {
            shared.signal();
        }
        accepted
    }

    pub fn input(&self, input: Input) -> bool {
        self.post_input(input, false)
    }

    fn post_input(&self, input: Input, fresh: bool) -> bool {
        if let Input::Key(key) = input {
            if key.phase == crate::Phase::Down {
                let state = self.0.shared.state.load();
                let held = !state.inbox.revokes_hold() && state.inputs.holds_key(key);
                if held || key.repeat_count > 0 {
                    return held;
                }
            }
        }
        self.admit_input(move |inputs, density| {
            let mut input = input;
            if let (Input::Pointer(sample), Some(density)) = (&mut input, density) {
                sample.density = density;
            }
            inputs.post(input, fresh)
        })
    }

    #[cfg(any(test, target_os = "android"))]
    pub(crate) fn post_motion(&self, motion: crate::input::MotionInput) -> bool {
        match motion {
            crate::input::MotionInput::Sample(input, fresh) => self.post_input(input, fresh),
            crate::input::MotionInput::Moves(samples) => {
                self.admit_input(move |inputs, density| inputs.post_moves(&samples, density))
            }
            crate::input::MotionInput::Cancel { at_ns, samples } => self
                .admit_input(move |inputs, density| inputs.post_cancel(&samples, at_ns, density)),
        }
    }

    fn admit_input(
        &self,
        post: impl Fn(&mut Inputs, Option<f32>) -> Posted + Send + Sync + 'static,
    ) -> bool {
        self.0.shared.activity_update(move |shared, state| {
            if state.inbox.closed {
                return Break(false);
            }
            let lifecycle_pending = state.inbox.pending();
            shared.apply_lifecycle(state);
            match post(Arc::make_mut(&mut state.inputs), state.windows.density) {
                Posted::Queued => Continue((true, true)),
                Posted::CanceledPrevious => Continue((false, true)),
                Posted::Refused if lifecycle_pending => Continue((false, false)),
                Posted::Repeat => Break(true),
                Posted::Refused => Break(false),
            }
        })
    }
}

impl<W: Send + 'static> FrameHandle<W> {
    #[cfg(any(target_os = "android", all(test, target_os = "linux")))]
    pub(crate) fn cancel_startup_or_release_ended(&self) -> bool {
        self.0.begin_frame_help();
        let (canceled, ended) = self.0.update_after_snapshot(
            || {},
            |state| {
                if state.inbox.closed && !state.product_claimed {
                    Break((true, None))
                } else if state.windows.needs_release() {
                    Continue((false, Some(state.windows.take_ended())))
                } else {
                    Break((false, None))
                }
            },
        );
        if let Some(ended) = ended {
            drop(ended.take(&self.0));
        }
        canceled
    }

    /// The wake must return at once and latch (for example NoticeWake).
    /// The consumer arms it, drains, then parks.
    pub fn register_wake(&self, wake: Wake) {
        let old = self.0.wake.write().unwrap().replace(wake.clone());
        drop(old);
        self.0.begin_frame_help();
        let state = self.0.state.load();
        if self.0.has_offered_activity(&state) || state.can_drain() || state.windows.has_work() {
            wake();
        }
    }

    pub fn drain(&mut self) -> Batch<W> {
        self.drain_with_exchange(|| {}, || {})
    }

    #[cfg(test)]
    fn drain_with(&mut self, entered: impl FnOnce()) -> Batch<W> {
        self.drain_with_exchange(entered, || {})
    }

    fn drain_with_exchange(
        &mut self,
        entered: impl FnOnce(),
        before_exchange: impl Fn(),
    ) -> Batch<W> {
        self.0.begin_frame_help();
        let drained = self.0.update_with(entered, before_exchange, |state| {
            if !state.can_drain() {
                // The snapshot may have been superseded while the frame was
                // suspended. Only return an empty batch if it is still current.
                return Break(None);
            }
            self.0.apply_lifecycle(state);
            let handoff = state.windows.drain();
            let inputs = state
                .inputs
                .pending()
                .then(|| Arc::make_mut(&mut state.inputs).claim());
            // A drain leaves at most the exclusive loss. Deferred edges
            // alternate from a gain, so the lifecycle bound fits behind it.
            for &(focused, at_ns, wall_ns) in std::mem::take(&mut state.deferred_focus).iter() {
                assert!(Arc::make_mut(&mut state.inputs).focus(focused, at_ns, wall_ns));
            }
            let inputs_pending = state.inputs.pending();
            // A save or terminal refusal must see the focus loss that precedes it.
            let lifecycle = state.lifecycle.take_prefix(state.save_suffix.take());
            let lifecycle_overflow = if std::mem::take(&mut state.loss_waits) {
                0
            } else {
                std::mem::take(&mut state.lifecycle_overflow)
            };
            state.inbox.delivered(lifecycle.len());
            Continue(Some((
                handoff,
                inputs,
                lifecycle,
                lifecycle_overflow,
                inputs_pending,
            )))
        });
        let Some((mut handoff, inputs, lifecycle, lifecycle_overflow, inputs_pending)) = drained
        else {
            return Batch {
                window: None,
                facts: None,
                lifecycle: VecDeque::new(),
                lifecycle_overflow: 0,
                inputs: VecDeque::new(),
            };
        };
        let facts = handoff.facts.take();
        let window = handoff.take(&self.0);
        let inputs = inputs.map_or_else(VecDeque::new, |inputs| {
            inputs.collect(
                #[cfg(test)]
                &self.0.drain_visits,
            )
        });
        if inputs_pending {
            self.0.signal();
        }
        Batch {
            window,
            facts,
            lifecycle,
            lifecycle_overflow,
            inputs,
        }
    }
}

impl<W: Send + 'static> Drop for FrameHandle<W> {
    fn drop(&mut self) {
        self.0.begin_frame_help();
        let handoff = self.0.update(|state| {
            state.inbox.closed = true;
            state.windows.end_all(None);
            state.windows.drain()
        });
        let wake = self.0.wake.write().unwrap().take();
        drop(handoff.take(&self.0));
        drop(wake);
    }
}

#[cfg(test)]
pub(crate) mod tests;
