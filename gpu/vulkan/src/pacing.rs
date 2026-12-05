//! Frame-thread pacing over a single display update source (LLP 1187.001 B4).
use crate::{PacedVulkanDevice, SurfacePlatform};
use exact_gpu_device::{
    Capabilities, Device, FrameExecutor, NoticeWake, Reply, SubmissionId, SurfaceId, TargetKind,
    Wait,
};
use std::{
    cell::Cell,
    num::NonZeroU32,
    rc::Rc,
    sync::{Arc, Mutex},
    thread::{self, Thread},
    time::{Duration, Instant},
};

const SECOND: u64 = 1_000_000_000;
const UNTAKEN: u8 = 4;
const POLL_INTERVAL: u64 = 1_000_000;

#[cfg(any(target_os = "android", test))]
pub(super) mod worker;

/// A source posts updates on the executor's monotonic clock. Start leaves the
/// source dormant until the sink requests callbacks. Startup begins without
/// blocking and readiness can be probed without waiting. Stop signals the worker
/// without waiting for it, even during startup. End stops and collects it by the
/// supplied deadline, retaining any unfinished join.
/// Startup and join completion unpark the frame thread.
pub trait UpdateSource {
    fn now(&self) -> u64;
    fn start(&mut self, sink: UpdateSink) -> Result<(), String>;
    fn ready(&mut self) -> Result<bool, String>;
    /// Wakes the source to request a callback if it has no callback posted.
    fn resume(&mut self);
    fn stop(&mut self);
    fn end(&mut self, until: Instant) -> Result<bool, String>;
    /// Parks the calling thread, consuming its unpark token if one is set.
    fn park(&mut self, duration: Option<Duration>);
}

/// A callback stamped with the time it ran, the display's expected
/// presentation time and the source interval.
#[derive(Clone, Copy, Debug)]
pub struct DisplayUpdate {
    pub at: u64,
    pub target: u64,
    /// The display interval in nanoseconds, or zero when it is still unknown.
    pub period: u64,
}

/// Identifies the run that asked for a callback.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct UpdateRequest(u64);

#[cfg(any(target_os = "android", test))]
#[derive(Default)]
struct TimelineHistory {
    greatest: Option<u64>,
    previous: Option<u64>,
    period: u64,
}

/// The pacing thread's handoff to the frame thread. At most one update is kept.
#[derive(Clone, Default)]
pub struct UpdateSink(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    run: u64,
    thread: Option<Thread>,
    enabled_at: u64,
    last_display: u64,
    last_taken: Option<u64>,
    rate: Option<NonZeroU32>,
    phase: u64,
    untaken: u8,
    #[cfg(test)]
    display_unparks: usize,
    pending: Option<DisplayUpdate>,
    fault: Option<String>,
    terminal: bool,
    #[cfg(any(target_os = "android", test))]
    timeline: TimelineHistory,
}

impl State {
    fn requested(&self) -> Option<UpdateRequest> {
        (self.thread.is_some() && !self.terminal && self.untaken < UNTAKEN)
            .then_some(UpdateRequest(self.run))
    }

    fn target_phase(&self, target: u64) -> Option<u64> {
        let Some(last) = self.last_taken else {
            return Some(0);
        };
        let elapsed = target.checked_sub(last).filter(|elapsed| *elapsed != 0)?;
        let Some(rate) = self.rate else {
            return Some(0);
        };
        let hz = u128::from(rate.get());
        let slot = u128::from(SECOND);
        let progress = u128::from(elapsed) * hz + u128::from(self.phase);
        // A 120 Hz clock can round both intervals on the way to a 60 Hz
        // target. Snap this timestamp error to the slot boundary.
        let rounding = (2 * hz).min(slot / 4);
        if progress + rounding < slot {
            return None;
        }
        let remainder = progress % slot;
        if remainder.min(slot - remainder) <= rounding {
            Some(0)
        } else {
            Some(remainder as u64)
        }
    }

    fn rearm(&mut self, now: u64) -> bool {
        let exhausted = self.untaken == UNTAKEN;
        self.untaken = 0;
        if exhausted {
            self.next_run();
            self.enabled_at = now;
        }
        exhausted
    }

    fn retire(&mut self) {
        self.thread = None;
        self.pending = None;
        self.untaken = 0;
        self.next_run();
    }

    /// A new run on the same display measures its period afresh. Its targets are on the
    /// same clock, so one at or before the greatest already seen is still a regression.
    fn next_run(&mut self) {
        self.run += 1;
        #[cfg(any(target_os = "android", test))]
        {
            self.timeline.previous = None;
        }
    }

    fn advances(&self, target: u64) -> bool {
        self.last_taken.is_none_or(|last| target > last)
            && self.pending.is_none_or(|pending| target > pending.target)
    }

    fn observe(&mut self, at: u64, update: Option<DisplayUpdate>) {
        self.last_display = self.last_display.max(at);
        let update = update.filter(|update| self.advances(update.target));
        if update.is_some_and(|update| self.target_phase(update.target).is_none()) {
            return;
        }
        self.untaken += 1;
        let wake = match update {
            Some(update) => self.pending.replace(update).is_none(),
            None => self.untaken == UNTAKEN && self.pending.is_none(),
        };
        if wake {
            self.unpark_display();
        }
    }

    fn unpark_display(&mut self) {
        #[cfg(test)]
        {
            self.display_unparks += 1;
        }
        self.thread.as_ref().unwrap().unpark();
    }
}

impl UpdateSink {
    /// A source posts one callback only when this returns a request, and
    /// returns that request with the callback. A stopped run's callback expires.
    pub fn requested(&self) -> Option<UpdateRequest> {
        self.0.lock().unwrap().requested()
    }

    #[cfg(any(target_os = "android", test))]
    pub(super) fn post_callback(&self, pending: &mut Option<UpdateRequest>, post: impl FnOnce()) {
        if pending.is_none()
            && let Some(request) = self.requested()
        {
            *pending = Some(request);
            post();
        }
    }

    /// Hand over an update, replacing an earlier one the frame thread has not taken.
    pub fn publish(&self, request: UpdateRequest, update: DisplayUpdate) {
        self.observe(request, update.at, Some(update));
    }

    /// Records a callback whose timeline could not supply a usable update.
    pub fn observed(&self, request: UpdateRequest, at: u64) {
        self.observe(request, at, None);
    }

    #[cfg(any(target_os = "android", test))]
    pub(super) fn timeline(
        &self,
        request: UpdateRequest,
        at: u64,
        (length, preferred): (usize, usize),
        deadline: impl Fn(usize) -> i64,
        target: impl Fn(usize) -> i64,
    ) {
        let previous = {
            let state = self.0.lock().unwrap();
            if state.requested() != Some(request) {
                return;
            }
            state.timeline.previous
        };
        let usable = |index| deadline(index) > at as i64;
        let picked = (preferred < length && usable(preferred))
            .then_some(preferred)
            .or_else(|| (0..length).find(|&index| usable(index)));
        let selected = picked.and_then(|index| {
            let expected = u64::try_from(target(index)).ok()?;
            let neighbor = if index == 0 { 1 } else { index - 1 };
            let period = if previous.is_none() && neighbor < length {
                u64::try_from(target(neighbor)).map_or(0, |time| expected.abs_diff(time))
            } else {
                0
            };
            Some((expected, period))
        });
        let mut state = self.0.lock().unwrap();
        if state.requested() != Some(request) {
            return;
        }
        let Some((expected, period)) = selected else {
            state.timeline.previous = None;
            state.observe(at, None);
            return;
        };
        let previous = state.timeline.previous;
        if !state.advances(expected) || state.timeline.greatest.is_some_and(|last| expected <= last)
        {
            state.observe(at, None);
            return;
        }
        let period = previous.map_or(period, |before| expected - before);
        state.timeline.greatest = Some(expected);
        state.timeline.previous = Some(expected);
        if period != 0 {
            state.timeline.period = period;
        }
        let period = state.timeline.period;
        state.observe(
            at,
            Some(DisplayUpdate {
                at,
                target: expected,
                period,
            }),
        );
    }

    fn observe(&self, request: UpdateRequest, at: u64, update: Option<DisplayUpdate>) {
        let mut state = self.0.lock().unwrap();
        if state.requested() == Some(request) {
            state.observe(at, update);
        }
    }

    /// Reports an asynchronous source failure once. A disabled run wakes nothing.
    pub fn fail(&self, reason: String) {
        self.report_fault(reason, false);
    }

    /// The source stopped producing updates and must be collected and restarted.
    pub fn exited(&self, reason: String) {
        self.report_fault(reason, true);
    }

    fn report_fault(&self, reason: String, terminal: bool) {
        let mut state = self.0.lock().unwrap();
        let wake = (terminal && !state.terminal) || state.fault.is_none();
        state.terminal |= terminal;
        if state.fault.is_none() {
            state.fault = Some(reason);
        }
        if wake && let Some(thread) = &state.thread {
            thread.unpark();
        }
    }
}

/// A Vulkan update does not bind an image. Acquire belongs to `PacedVulkanDevice::submit`.
/// Android includes this executor. Other targets select it with `frame-pacing`.
pub struct VulkanFrameExecutor<S: UpdateSource> {
    source: S,
    sink: UpdateSink,
    source_state: SourceState,
    enabled: bool,
    requested: Capabilities,
    validation: bool,
    platform: Option<SurfacePlatform>,
    generation: u32,
    closing: Option<Closing>,
    poll_deadline: Rc<Cell<Option<u64>>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SourceState {
    Closed,
    Starting(Instant),
    Retiring(Instant),
    Running,
}

const STARTUP_TIMEOUT: &str =
    "Android pacing thread did not become ready within the bound; fix: retry updates";
const SHUTDOWN_TIMEOUT: &str =
    "Android pacing thread did not close within the bound; fix: retry source shutdown";

impl<S: UpdateSource> VulkanFrameExecutor<S> {
    pub fn with_source(
        source: S,
        requested: Capabilities,
        validation: bool,
        platform: Option<SurfacePlatform>,
    ) -> Self {
        Self {
            source,
            requested,
            validation,
            platform,
            sink: UpdateSink::default(),
            source_state: SourceState::Closed,
            enabled: false,
            generation: 0,
            closing: None,
            poll_deadline: Rc::default(),
        }
    }

    fn configure(&mut self, enabled: bool) -> Result<(), String> {
        let until = Instant::now() + crate::present::BOUND;
        if enabled {
            while let Some(delay) = self.advance_source(Some(until))? {
                thread::park_timeout(delay);
            }
        } else {
            self.stop_source(until)?;
        }
        self.enabled = enabled;
        Ok(())
    }

    fn advance_source(
        &mut self,
        retirement_deadline: Option<Instant>,
    ) -> Result<Option<Duration>, String> {
        let terminal = self.sink.0.lock().unwrap().terminal;
        if terminal && self.source_state == SourceState::Running {
            self.retire_source();
        }
        if matches!(self.source_state, SourceState::Retiring(_))
            && !self.collect_source(retirement_deadline.unwrap_or_else(Instant::now))?
        {
            let delay = self.transition_delay(retirement_deadline);
            if !delay.is_zero() {
                return Ok(Some(delay));
            }
            if !self.collect_source(Instant::now())? {
                self.source_state = SourceState::Retiring(Instant::now() + crate::present::BOUND);
                return Err(SHUTDOWN_TIMEOUT.into());
            }
        }
        if self.source_state == SourceState::Closed {
            self.sink.0.lock().unwrap().terminal = false;
            self.source_state = SourceState::Starting(Instant::now() + crate::present::BOUND);
            if let Err(reason) = self.source.start(self.sink.clone()) {
                self.retire_source();
                return Err(reason);
            }
        }
        if matches!(self.source_state, SourceState::Starting(_)) {
            let ready = match self.source.ready() {
                Ok(false) => {
                    let delay = self.transition_delay(None);
                    if !delay.is_zero() {
                        return Ok(Some(delay));
                    }
                    // The worker may have become ready between the first probe and the deadline read.
                    self.source.ready()
                }
                ready => ready,
            };
            match ready {
                Ok(true) => {}
                Ok(false) => {
                    self.retire_source();
                    return Err(STARTUP_TIMEOUT.into());
                }
                Err(reason) => {
                    self.retire_source();
                    return Err(reason);
                }
            }
            self.source_state = SourceState::Running;
            let mut state = self.sink.0.lock().unwrap();
            state.last_display = 0;
            state.enabled_at = self.source.now();
            state.thread = Some(thread::current());
            drop(state);
            self.source.resume();
        }
        Ok(None)
    }

    fn retire_source(&mut self) {
        if matches!(
            self.source_state,
            SourceState::Starting(_) | SourceState::Running
        ) {
            self.sink.0.lock().unwrap().retire();
            self.source.stop();
            self.source_state = SourceState::Retiring(Instant::now() + crate::present::BOUND);
        }
    }

    fn transition_delay(&self, until: Option<Instant>) -> Duration {
        let deadline = match self.source_state {
            SourceState::Starting(deadline) | SourceState::Retiring(deadline) => deadline,
            _ => unreachable!("pacing worker has no pending transition"),
        };
        until
            .unwrap_or(deadline)
            .min(deadline)
            .saturating_duration_since(Instant::now())
    }

    fn collect_source(&mut self, until: Instant) -> Result<bool, String> {
        let SourceState::Retiring(retirement_deadline) = self.source_state else {
            unreachable!("only a retiring worker can be collected");
        };
        let closed = self.source.end(until.min(retirement_deadline))?;
        if closed {
            self.source_state = SourceState::Closed;
        }
        Ok(closed)
    }

    fn stop_source(&mut self, until: Instant) -> Result<(), String> {
        self.retire_source();
        if matches!(self.source_state, SourceState::Retiring(_)) && !self.collect_source(until)? {
            self.source_state = SourceState::Retiring(Instant::now() + crate::present::BOUND);
            return Err(SHUTDOWN_TIMEOUT.into());
        }
        Ok(())
    }

    fn set_rate_cap(&mut self, hz: NonZeroU32) {
        let mut state = self.sink.0.lock().unwrap();
        if state.rate != Some(hz) {
            state.rate = Some(hz);
            state.phase = 0;
        }
        if state
            .pending
            .is_some_and(|update| state.target_phase(update.target).is_none())
        {
            state.pending = None;
            let resume = state.rearm(self.source.now());
            drop(state);
            if resume {
                self.source.resume();
            }
        }
    }
}

impl<S: UpdateSource> FrameExecutor<PacedVulkanDevice> for VulkanFrameExecutor<S> {
    type Binding = ();

    fn wait(
        &mut self,
        wake: &NoticeWake,
        deadline: Option<u64>,
        bound_ns: u64,
    ) -> Result<Wait<()>, String> {
        let called = self.source.now();
        loop {
            let mut state = self.sink.0.lock().unwrap();
            if let Some(error) = state.fault.take() {
                return Err(error);
            }
            if wake.interrupted() {
                return Ok(Wait::Wake);
            }
            let now = self.source.now();
            if deadline.is_some_and(|at| now >= at) {
                return Ok(Wait::Deadline);
            }
            if self.enabled && (self.source_state != SourceState::Running || state.terminal) {
                drop(state);
                if let Some(remaining) = self.advance_source(None)? {
                    let remaining = deadline.map_or(remaining, |at| {
                        remaining.min(Duration::from_nanos(at.saturating_sub(self.source.now())))
                    });
                    self.source.park(Some(remaining));
                }
                continue;
            }
            let rest = if state.thread.is_some() {
                if let Some(update) = state.pending.take() {
                    let resume = state.rearm(now);
                    let usable = update.target > now;
                    if usable {
                        state.phase = state.target_phase(update.target).unwrap();
                        state.last_taken = Some(update.target);
                    }
                    drop(state);
                    if resume {
                        self.source.resume();
                    }
                    if !usable {
                        continue;
                    }
                    return Ok(Wait::Update {
                        target: update.target,
                        period: update.period,
                        kind: TargetKind::Display,
                        binding: (),
                    });
                }
                if state.untaken == UNTAKEN {
                    state.rearm(now);
                    drop(state);
                    self.source.resume();
                    continue;
                }
                let rest = called
                    .max(state.last_display)
                    .max(state.enabled_at)
                    .saturating_add(bound_ns);
                if now >= rest {
                    return Ok(Wait::Rest);
                }
                Some(rest)
            } else {
                None
            };
            drop(state);
            let until = match (deadline, rest) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            self.source
                .park(until.map(|at| Duration::from_nanos(at - now)));
        }
    }

    fn updates(&mut self, enabled: bool) -> Result<(), String> {
        if let Some(error) = self.sink.0.lock().unwrap().fault.take() {
            return Err(error);
        }
        self.configure(enabled)
    }

    fn poll_by(&self, d: &PacedVulkanDevice) -> Option<u64> {
        if !d.replies.is_empty() {
            return Some(0);
        }
        if d.loss.is_some() {
            return None;
        }
        // Read warming before loss so the last worker cannot finish between the checks
        // and leave a newly published loss without a scheduled poll.
        if d.launch.kept.warming()
            || d.cx.warming_lost()
            || !d.flight.is_empty()
            || !d.faults.is_empty()
        {
            let mut observer = d.mode.deadlines.borrow_mut();
            if observer.as_ptr() != Rc::as_ptr(&self.poll_deadline) {
                *observer = Rc::downgrade(&self.poll_deadline);
                self.poll_deadline.set(None);
            }
            let next = self.poll_deadline.get().unwrap_or_else(|| {
                let at = self.source.now().saturating_add(POLL_INTERVAL);
                self.poll_deadline.set(Some(at));
                at
            });
            Some(next)
        } else {
            d.earliest_timing_expiry()
        }
    }

    fn expires(&self, d: &PacedVulkanDevice, id: SubmissionId, began: u64) -> u64 {
        d.timing_expiry(id, began)
    }

    fn visible(&mut self, d: &mut PacedVulkanDevice, shown: bool) -> Result<(), String> {
        d.surface_live()?;
        d.mode.visible = shown;
        Ok(())
    }

    fn rate(
        &mut self,
        d: &mut PacedVulkanDevice,
        surface: SurfaceId,
        hz: NonZeroU32,
    ) -> Result<(), String> {
        d.surface_live()?;
        d.request_surface_rate(surface, hz)?;
        self.set_rate_cap(hz);
        Ok(())
    }

    fn register(&mut self, d: &mut PacedVulkanDevice, bundle: &[u8]) -> Result<(), String> {
        d.register_manifest(bundle)
    }

    fn end_generation(&mut self, device: &mut PacedVulkanDevice) -> Vec<Reply> {
        self.generation = self.generation.max(device.generation());
        device.end_presentations(Instant::now() + crate::present::BOUND)
    }

    fn close_retained_generation(&mut self) -> Vec<Reply> {
        match self.closing.take() {
            Some(Closing::Native(mut device)) => {
                let until = Instant::now() + crate::present::BOUND;
                let _ = self.stop_source(until);
                // The device's drop closes under the same deadline.
                device.end_presentations(until)
            }
            Some(Closing::Released(old)) => old.replies,
            None => Vec::new(),
        }
    }

    fn recover(
        &mut self,
        old: Option<PacedVulkanDevice>,
        generation: u32,
    ) -> Result<PacedVulkanDevice, String> {
        let until = Instant::now() + crate::present::BOUND;
        let previous = old.as_ref().map_or(self.generation, |device| {
            self.generation.max(device.generation())
        });
        let refused = |why: &str| {
            format!(
                "Vulkan generation {previous} cannot serve generation {generation} ({why}); fix: open the next generation with a fresh surface"
            )
        };
        if self.closing.is_some() && old.is_some() {
            return Err(refused(
                "a generation is already closing; retry with no device",
            ));
        }
        let mismatch =
            generation == 0 || (previous != 0 && previous.checked_add(1) != Some(generation));
        if mismatch && old.is_none() {
            return Err(refused("generation mismatch"));
        }
        if let Some(old) = old {
            if old.generation() < self.generation {
                return Err(refused(
                    "the supplied device belongs to an older generation",
                ));
            }
            self.generation = previous;
            self.closing = Some(Closing::Native(Box::new(old)));
        }
        self.stop_source(until).map_err(|why| refused(&why))?;
        let mut retired = self.sink.0.lock().unwrap();
        let fresh = State {
            fault: retired.fault.take(),
            #[cfg(any(target_os = "android", test))]
            timeline: TimelineHistory {
                period: retired.timeline.period,
                ..TimelineHistory::default()
            },
            ..State::default()
        };
        drop(retired);
        self.sink = UpdateSink(Arc::new(Mutex::new(fresh)));
        if mismatch {
            return Err(refused("generation mismatch"));
        }
        if let Some(Closing::Native(old)) = &mut self.closing {
            old.close_generation(until, crate::generation::Close::Recover)
                .map_err(|error| {
                    refused(&format!("old Vulkan generation did not close ({error:?})"))
                })?;
            self.closing = Some(Closing::Released(ClosedDevice {
                instance: old.cx.reopen_instance(),
                replies: std::mem::take(&mut old.replies),
                requested: old.capabilities(),
                validation: old.validation,
                timeline: old.timeline,
            }));
        }
        let mut device = match &self.closing {
            Some(Closing::Released(old)) => old.open(),
            Some(Closing::Native(_)) => unreachable!("generation closed above"),
            None => {
                PacedVulkanDevice::open_for(self.requested, self.validation, true, self.platform)
            }
        }
        .map_err(|why| refused(&why))?;
        if let Some(Closing::Released(old)) = self.closing.take() {
            device.replies = old.replies;
        }
        self.poll_deadline = Rc::default();
        device.table.reset(generation);
        self.generation = generation;
        Ok(device)
    }
}

enum Closing {
    Native(Box<PacedVulkanDevice>),
    Released(ClosedDevice),
}

struct ClosedDevice {
    instance: crate::ffi::ReopenInstance,
    replies: Vec<crate::Reply>,
    requested: Capabilities,
    validation: bool,
    timeline: bool,
}

impl ClosedDevice {
    fn open(&self) -> Result<PacedVulkanDevice, String> {
        let context = self
            .instance
            .open::<crate::presentation_mode::Paced>(self.timeline, self.requested)?;
        PacedVulkanDevice::from_context(context, self.requested, self.validation, self.timeline)
    }
}

impl<S: UpdateSource> Drop for VulkanFrameExecutor<S> {
    fn drop(&mut self) {
        let until = Instant::now() + crate::present::BOUND;
        let _ = self.stop_source(until);
        if let Some(Closing::Native(device)) = self.closing.take() {
            device.drop_by(until);
        }
    }
}

#[cfg(test)]
#[path = "../tests/support/pacing.rs"]
pub(crate) mod tests;
