//! Moving the clock: every timer, `then`, queue `next` and drop deadline due
//! by a time runs, each its own commit, on a seek clock at its own due time
//! and on a live clock as the host's clock reads when it runs (the timers
//! RFC, D1–D4).

use super::*;

mod data_timers;
mod inputs;
mod step;
pub use step::{ScheduledOccurrence, ScheduledSource, ScheduledStep};

/// How the runner's clock moves: whether the host presents frames, and the
/// host's live clock when one owns it (D1; none is a seek clock).
#[derive(Default)]
pub(super) struct Clock {
    /// The host presents frames: frame tasks fire only at `frame` (LLP 1073 D4)
    pub(super) presenting: bool,
    pub(super) native_timers: bool,
    pub(super) waits: WaitKinds,
    pub(super) admission: Option<f64>,
    pub(super) admitting: bool,
    pub(super) takeover: Option<f64>,
    frame_turn: Option<(f64, std::collections::VecDeque<usize>)>,
    pub(super) sample: Option<Box<dyn FnMut() -> f64>>,
    /// The scheduling instant of the callback running, which the `then`s and
    /// queue `next`s it arms inherit (D2)
    instant: Option<f64>,
    pub(super) trace: Option<Vec<super::trace::Ran>>,
    pub(super) untraced_change: bool,
    #[cfg(test)]
    pub(super) timer_visits: TimerVisits,
    /// When the commit running started, or the input or reply it serves
    /// arrived
    started: f64,
    /// An input or reply is running: its commits keep its arrival.
    arrived: Arrival,
    /// Answers waiting on their own timers (`data_timers.rs`)
    data: data_timers::DataTimers,
    /// Inputs waiting on the work due by their arrival (`inputs.rs`)
    held: std::collections::VecDeque<inputs::Held>,
}

#[cfg(test)]
#[derive(Default)]
pub(super) struct TimerVisits {
    pub(super) due_row: usize,
    pub(super) selection: usize,
    pub(super) checkpoint: usize,
    pub(super) gates: usize,
}

#[cfg(test)]
impl TimerVisits {
    pub(super) fn checkpoint(&mut self, rows: usize) {
        self.checkpoint += rows - usize::from(self.due_row < rows);
    }

    pub(super) fn gate(&mut self, row: usize) {
        self.gates += usize::from(row != self.due_row);
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Arrival {
    #[default]
    None,
    Current,
    Held,
}

impl<D: DataSource> Runner<D> {
    /// Move the clock to `now_ms`, firing every timer due, in order — the
    /// commits alone, or the refusal that stopped it. Tests use this; a host
    /// uses [`Runner::advance_timed`], which keeps the commits before a
    /// refusal and the time each was made. A change task yields early for
    /// its receipt to be applied before another advance.
    pub fn advance(&mut self, now_ms: f64) -> Result<Vec<CommitReceipt>, RunnerError> {
        let a = self.advance_timed(now_ms);
        match a.error {
            Some(e) => Err(e),
            None => Ok(a.receipts.into_iter().map(|t| t.receipt).collect()),
        }
    }

    /// An input at the host's time `now_ms`: the clock moves there first,
    /// firing every timer due by then, so the action's `performanceNow()` — and a sound
    /// it schedules (LLP 1096 D3) — is the event's time, as on the JS
    /// target, not the last timer's. The commits in order, the event's last,
    /// at `now_ms`; a timer's refusal rides along, the work due after it
    /// goes on and the event still runs. When a change action yields for its
    /// receipt (`needs_apply`), the event waits: the host applies the
    /// receipts and advances again, and the event runs once what was due by
    /// `now_ms` has (`inputs.rs`).
    pub fn dispatch_at(&mut self, view: ViewId, event: Event, now_ms: f64) -> Advanced {
        self.hold_event(view, event, now_ms)
    }

    /// Native Forward at the host's time, as [`Runner::dispatch_at`] runs
    /// an event.
    pub fn host_forward_at(&mut self, root: ViewId, now_ms: f64) -> Advanced {
        self.hold_forward(root, now_ms)
    }

    /// Move the clock to `now_ms`, firing every timer due, in order, each at
    /// its own due time. A change action yields with `needs_apply`: the host
    /// applies the receipts, then advances again toward the same cutoff.
    /// A refusal stops the advance there: the commits so
    /// far are returned with their times, the clock stays at the refusing
    /// timer's due time, and the refusal rides along. Frame tasks fire their
    /// virtual frames here unless the host presents frames
    /// ([`Runner::present_frames`]; LLP 1073 D3). That is a seek clock; a
    /// live one is [`Runner::set_live_clock`]'s.
    pub fn advance_timed(&mut self, now_ms: f64) -> Advanced {
        self.advance_within(self.seek_cutoff(now_ms), false, true, false)
    }

    /// Seek through at most one scheduled callback. A receipt yields with
    /// `needs_apply`, so the caller commits its writes and effects before the
    /// next callback, including another at the same deadline. With no callback
    /// due, the clock reaches the cutoff as in [`Self::advance_timed`].
    pub fn advance_one_timed(&mut self, now_ms: f64) -> Advanced {
        self.advance_within(self.seek_cutoff(now_ms), false, true, true)
    }

    /// Give the runner the host's live clock, or `None` (the default) for a
    /// seek clock: the agent's, a test's, a replay's (the timers RFC, D1). On
    /// a live clock every commit observes `sample()`, the clock as it starts,
    /// never earlier than the last, and ends with another sample. An advance
    /// runs what is due by its cutoff in the order it was scheduled, a `then`
    /// or queue `next` a callback arms taking the callback's place (D2); a
    /// repeating timer that missed beats fires once, and its next beat is the
    /// first of its phase after its callback completes, while one its
    /// callback cancelled stays cancelled and one it rekeyed starts from that
    /// completion (D3). Virtual frames restart from the completion too.
    pub fn set_live_clock(&mut self, sample: Option<Box<dyn FnMut() -> f64>>) {
        if sample.is_none() && self.clock_live() {
            self.sample();
            self.clock.takeover = Some(self.now_ms);
        } else if sample.is_some() {
            self.clock.takeover = None;
        }
        self.clock.admission = None;
        self.clock.frame_turn = None;
        self.clock.sample = sample;
    }

    /// Whether a host's live clock owns the runner's (none is a seek clock).
    pub(super) fn clock_live(&self) -> bool {
        self.clock.sample.is_some()
    }

    /// On a live clock, move the clock to a fresh sample; a sample that is no
    /// clock time (not finite, or past [`MAX_CLOCK_MS`]) moves nothing.
    pub(super) fn sample(&mut self) {
        if let Some(sample) = self
            .clock
            .sample
            .as_mut()
            .filter(|_| self.clock.arrived != Arrival::Held)
        {
            let t = sample();
            if t.is_finite() && t <= MAX_CLOCK_MS {
                self.now_ms = self.now_ms.max(t);
            }
        }
    }

    /// When a `then` or queue `next` armed now is due: with its parent
    /// callback's place, or the arrival of the commit that armed it (D2).
    pub(super) fn armed_at(&self) -> f64 {
        self.clock.instant.unwrap_or(self.clock.started)
    }

    /// Before a commit: sample the clock, and keep when it started.
    pub(super) fn start_commit(&mut self) {
        self.sample();
        if self.clock.admitting {
            self.clock.instant = Some(self.now_ms);
        }
        if self.clock.arrived == Arrival::None {
            self.clock.started = self.now_ms;
        }
    }

    /// Run an input or a reply that arrives now: what its commits arm takes
    /// its arrival's place (D2), and its handler's arguments observe it.
    pub(super) fn arrived<T>(&mut self, run: impl FnOnce(&mut Self) -> T) -> T {
        self.start_commit();
        let arrived = self.clock.arrived;
        if arrived == Arrival::None {
            self.clock.arrived = Arrival::Current;
        }
        let result = run(self);
        self.clock.arrived = arrived;
        result
    }

    /// Whether the host presents frames (LLP 1073 D4): while it does, frame
    /// tasks fire only at [`Runner::frame`]; while it doesn't (the default:
    /// tests, and the agent's seekable clock), every advance fires their
    /// virtual frames. A host turns it on when its display drives the clock
    /// and off when the agent's clock takes over.
    pub fn present_frames(&mut self, on: bool) {
        self.clock.presenting = on;
    }

    /// A presented frame at `now_ms` (LLP 1073 D2, D4): timers due by then
    /// fire as [`Runner::advance_timed`] fires them, then every frame task
    /// once, at `now_ms`, in plan order; a frame missed is never caught up.
    /// Each task's virtual frames restart from `now_ms` (`super::virtual_frame`).
    /// On a live clock, timers due by the clock's sample fire, not by the
    /// presentation target `now_ms`, and frame tasks observe the clock.
    pub fn frame(&mut self, now_ms: f64) -> Advanced {
        let cutoff = if self.clock.sample.is_some() {
            self.sample();
            self.now_ms
        } else {
            now_ms
        };
        let presenting = std::mem::replace(&mut self.clock.presenting, true);
        let mut a = self.advance_timed(cutoff);
        self.clock.presenting = presenting;
        // A refused `next` is journaled and the frame goes on: its frame
        // tasks fire, and the `next` waits for a later wake (LLP 1092 D3).
        let next_refused = std::mem::take(&mut self.queues.stopped_on_next);
        if a.needs_apply || (a.error.is_some() && !next_refused) || !self.wants_frames() {
            return a;
        }
        let tail =
            self.frame_tasks_with_limit(now_ms, TIMER_FIRE_LIMIT.saturating_sub(a.receipts.len()));
        a.receipts.extend(tail.receipts);
        a.error = tail.error;
        a.now_ms = tail.now_ms;
        a
    }

    /// Run only the frame tasks, after a host has applied an admission turn.
    pub fn frame_tasks(&mut self, now_ms: f64) -> Advanced {
        self.frame_tasks_with_limit(now_ms, TIMER_FIRE_LIMIT)
    }

    /// Finish a presented frame, continuing its remaining tasks after recoverable refusals.
    /// Hosts apply the collected commits together, as they do for [`Runner::frame`].
    pub fn complete_frame_tasks(&mut self, now_ms: f64) -> Advanced {
        let mut result = self.frame_tasks(now_ms);
        while self.clock.frame_turn.is_some() && now_ms.is_finite() && now_ms <= MAX_CLOCK_MS {
            let tail = self.frame_tasks(now_ms);
            result.receipts.extend(tail.receipts);
            result.now_ms = tail.now_ms;
            result.error = result.error.or(tail.error);
        }
        result
    }

    fn frame_tasks_with_limit(&mut self, now_ms: f64, limit: usize) -> Advanced {
        let mut a = Advanced {
            receipts: Vec::new(),
            now_ms: self.now_ms,
            error: None,
            stopped_on_request: false,
            needs_apply: false,
        };
        if !now_ms.is_finite() || now_ms > MAX_CLOCK_MS {
            a.error = Some(if now_ms.is_finite() {
                RunnerError::ClockOutOfRange
            } else {
                RunnerError::NonFiniteClock
            });
            return a;
        }
        if !self.clock_live() {
            self.now_ms = self.now_ms.max(now_ms);
        }
        let at = self.now_ms;
        // Snapshot armed tasks so a task armed by this frame waits for its next frame
        if self
            .clock
            .frame_turn
            .as_ref()
            .is_none_or(|(at, _)| *at != now_ms)
        {
            let armed = (0..self.plan.timers.len())
                .filter(|&i| self.plan.timers[i].frame && self.timers[i].armed)
                .collect();
            self.clock.frame_turn = Some((now_ms, armed));
        }
        while self
            .clock
            .frame_turn
            .as_ref()
            .is_some_and(|(_, pending)| !pending.is_empty())
        {
            if a.receipts.len() == limit {
                a.error = Some(RunnerError::TimerFireLimit {
                    limit: TIMER_FIRE_LIMIT,
                });
                a.now_ms = self.now_ms;
                return a;
            }
            let i = self
                .clock
                .frame_turn
                .as_mut()
                .unwrap()
                .1
                .pop_front()
                .unwrap();
            if !self.timers[i].armed {
                continue;
            }
            self.timers[i].base = at;
            self.timers[i].k = 1;
            self.timers[i].next_ms = super::virtual_frame(at, 1);
            if !self.ids.work.sites.is_empty() {
                self.ids.work.timer_firings[6] += 1;
            }
            let action = self.plan.timers[i].action;
            match self.scheduled(at, |r| r.traced_action("task", action, Vec::new(), &[])) {
                Ok(receipt) => a.receipts.push(Timed {
                    at_ms: self.now_ms,
                    receipt,
                }),
                Err(e) => {
                    let what = format!(
                        "frame {} ({})",
                        i,
                        self.plan.str(self.plan.action(action).name)
                    );
                    let failed = Err(e);
                    self.log_outcome(&what, &failed);
                    a.error = failed.err();
                    a.now_ms = self.now_ms;
                    return a;
                }
            }
        }
        self.clock.frame_turn = None;
        a.now_ms = self.now_ms;
        a
    }

    /// [`Runner::advance_timed`], stopping after the first timer whose
    /// commit hands the host a request: the clock stays at that timer's due
    /// time, for the host to land the reply before advancing again. The
    /// runner keeps one request per target (LLP 1016 D5), so the next tick's
    /// send would drop it. An agent's clock jump advances this way (LLP
    /// 1012); on the wall clock, replies land between ticks by themselves.
    pub fn advance_until_request(&mut self, now_ms: f64) -> Advanced {
        self.advance_within(self.seek_cutoff(now_ms), true, true, false)
    }

    /// Settle a held arrival first. Otherwise, run landed answers' `then`s
    /// and due change actions at the current clock without elapsed timers.
    /// This is how an agent's input ends
    /// (LLP 1012 §2), so the next operation sees what the input settled —
    /// a wall-clock host runs them at once by itself (`timer_due_ms`).
    pub fn land_then(&mut self) -> Advanced {
        self.advance_within(self.now_ms, false, false, false)
    }

    /// [`Runner::land_then`] when the earliest work due is an answer's
    /// `then`, a queue's `next`, a change action or a transport or MIDI answer; otherwise
    /// nothing, so no timer due before it is overtaken. A host that runs
    /// timer advances without waiting for them runs this while it waits, so
    /// an answer and what its `then` does show in one frame (LLP 1016.001
    /// D3, LLP 1072.000 §4 B).
    pub fn land_then_first(&mut self) -> Advanced {
        let then = self
            .then_due
            .iter()
            .chain(&self.queues.next_due)
            .chain([&self.transport.answer_due, &self.midi.answer_due])
            .chain(
                self.timers
                    .iter()
                    .zip(&self.plan.timers)
                    .filter(|(_, row)| row.change)
                    .map(|(t, _)| &t.next_ms),
            )
            .copied()
            .filter(|ms| ms.is_finite())
            .reduce(f64::min);
        if then.is_none() || then != self.timer_due_ms() {
            return Advanced {
                receipts: Vec::new(),
                now_ms: self.now_ms,
                error: None,
                stopped_on_request: false,
                needs_apply: false,
            };
        }
        self.land_then()
    }

    fn seek_cutoff(&self, now_ms: f64) -> f64 {
        if self.clock.sample.is_none() && now_ms.is_finite() {
            self.clock.takeover.map_or(now_ms, |at| now_ms.max(at))
        } else {
            now_ms
        }
    }

    /// [`Self::advance_steps`] with the wakes (LLP 1133.017 D6): a wake's
    /// deadline within the advance expires it there, after the work due
    /// before it, and what the wakes can deliver is delivered after. No
    /// timer fires while a wake runs unseen.
    fn advance_within(
        &mut self,
        now_ms: f64,
        until_request: bool,
        timers: bool,
        one: bool,
    ) -> Advanced {
        if self.clock.held.is_empty() {
            return self.advance_due(now_ms, until_request, timers, one, None);
        }
        let mut a = self.run_held(now_ms, until_request, one);
        if a.error.is_some() || a.stopped_on_request || a.needs_apply || !self.clock.held.is_empty()
        {
            return a;
        }
        // An input's receipt is applied before a change action it made due.
        if !a.receipts.is_empty() && (one || self.change_due_by(now_ms)) {
            a.needs_apply = true;
            return a;
        }
        let rest = self.advance_due(now_ms, until_request, timers, one, None);
        a.receipts.extend(rest.receipts);
        a.now_ms = rest.now_ms;
        a.error = rest.error;
        a.stopped_on_request = rest.stopped_on_request;
        a.needs_apply = rest.needs_apply;
        a
    }

    /// Whether a change action is due by `now_ms`.
    fn change_due_by(&self, now_ms: f64) -> bool {
        (self.timers.iter().enumerate())
            .any(|(i, t)| self.plan.timers[i].change && t.next_ms <= now_ms)
    }

    /// Run the scheduled segments, sharing the fire allowance when serving a held input.
    fn advance_due(
        &mut self,
        now_ms: f64,
        until_request: bool,
        timers: bool,
        one: bool,
        mut remaining: Option<&mut u16>,
    ) -> Advanced {
        let unseen = self.wake_stops_timers();
        let deadline = self
            .wake_deadline()
            .filter(|d| now_ms.is_finite() && *d <= now_ms);
        let cutoff = deadline.map_or(now_ms, |at| at.max(self.now_ms));
        let mut a = self.advance_steps(
            cutoff,
            until_request,
            timers && !unseen,
            one,
            remaining.as_deref_mut(),
        );
        if a.error.is_some() || a.stopped_on_request || a.needs_apply {
            return a;
        }
        let at_ms = self.now_ms;
        let (receipts, error) = if deadline.is_some() {
            self.expire_wake()
        } else {
            self.step_wakes()
        };
        let wake_changed_due =
            remaining.is_some() && (!receipts.is_empty() || (unseen && !self.wake_stops_timers()));
        a.receipts
            .extend(receipts.into_iter().map(|receipt| Timed { at_ms, receipt }));
        a.error = error;
        if a.error.is_some() || (deadline.is_none() && !wake_changed_due) {
            return a;
        }
        if !a.receipts.is_empty() && (one || self.change_due_by(now_ms)) {
            a.needs_apply = true;
            return a;
        }
        let rest = self.advance_due(now_ms, until_request, timers, one, remaining);
        a.receipts.extend(rest.receipts);
        a.now_ms = rest.now_ms;
        a.error = rest.error;
        a.stopped_on_request = rest.stopped_on_request;
        a.needs_apply = rest.needs_apply;
        a
    }

    fn advance_steps(
        &mut self,
        now_ms: f64,
        until_request: bool,
        timers: bool,
        one: bool,
        mut remaining: Option<&mut u16>,
    ) -> Advanced {
        let live = self.clock.sample.is_some();
        // A host that presents frames fires frame tasks at `frame`; else
        // their virtual frames are timers (LLP 1073 D3).
        let frames = !self.clock.presenting;
        let mut receipts = Vec::new();
        if !now_ms.is_finite() {
            return stopped_advance(self.now_ms, receipts, Some(RunnerError::NonFiniteClock));
        }
        // A live clock's cutoff may be behind what its last callback
        // observed: the work due by the cutoff still runs (D2).
        if now_ms < self.now_ms && !live {
            return stopped_advance(self.now_ms, receipts, None);
        }
        if now_ms > MAX_CLOCK_MS {
            return stopped_advance(self.now_ms, receipts, Some(RunnerError::ClockOutOfRange));
        }
        let mut landed = now_ms;
        let mut stopped_on_request = false;
        self.queues.stopped_on_next = false;
        let before = self.trace_configuration();
        // A module's value ticket that timed out by now (LLP 1133.002 §6).
        self.module_deadlines(now_ms);
        // A listed entry now due, and an app's list another session changed.
        self.listed_due(now_ms);
        self.pump_presence();
        if before.is_some() && before != self.trace_configuration() {
            self.clock.untraced_change = true;
        }
        let mut work_spent = None;
        loop {
            if one && !receipts.is_empty() {
                return Advanced {
                    receipts,
                    now_ms: self.now_ms,
                    error: None,
                    stopped_on_request: false,
                    needs_apply: true,
                };
            }
            let due = self.due_timer(now_ms, timers, frames, |i| self.timer_execution(i));
            // A sequence's end is a timer after every task (LLP 1125 D2): its
            // index is the last; its own wake (a fill, the count-in's end)
            // comes after everything due at the same time (D3).
            let wake = Some(self.seek_cutoff(self.transport.wake_due()))
                .filter(|at| timers && *at <= now_ms);
            let before_wake = |at: f64| wake.is_none_or(|w| at <= w);
            // An answer's own timer (`data_timers.rs`): what is due before it
            // goes first, and so does what is due with it; nothing later does,
            // so the clock never goes back to it.
            let data_at = self
                .data_timer_due_ms()
                .map(|at| self.seek_cutoff(at))
                .filter(|at| timers && *at <= now_ms);
            let before_data = |at: f64| data_at.is_none_or(|data| at <= data);
            let ended = Some(self.seek_cutoff(self.transport.ended_due()))
                .filter(|at| timers && *at <= now_ms && before_wake(*at) && before_data(*at))
                .filter(|at| due.is_none_or(|(_, timer)| *at < timer));
            let due = due.filter(|(_, at)| ended.is_none() && before_wake(*at));
            let timer_at = due.map(|(_, at)| at).or(ended);
            // A re-ask is a request's, not an authored timer's: it comes due
            // while timers wait on an unseen wake or call, which owns it.
            // Nor past a drop's hold deadline, which goes first, or waits
            // with the timers.
            // Every candidate is ordered by the earliest re-ask, even one a
            // hold deadline keeps from going while the hold goes first. With
            // the timers held the hold waits, and so does that re-ask, but
            // nothing else waits on it: an unseen wake's `then` would keep
            // the timers held until its expiry.
            let hold = self.reorder_deadline().filter(|at| *at <= now_ms);
            let earliest = self.reask_due(now_ms).filter(|(_, at)| {
                timer_at.is_none_or(|timer| *at <= timer) && before_wake(*at) && before_data(*at)
            });
            let reask = earliest.filter(|(_, at)| hold.is_none_or(|hold| *at < hold));
            let order = if timers { earliest } else { reask };
            let ready = |at: f64| {
                timer_at.is_none_or(|timer| at <= timer)
                    && before_wake(at)
                    && order.is_none_or(|(_, reask)| at <= reask)
                    && before_data(at)
            };
            // An answer's `then` goes before a timer due at the same time: the
            // answer landed first. A queue's `next` goes after the `then`s and
            // before the timers (LLP 1092 D3). `exactTransport`'s answer is a
            // `then` after every mutation's (LLP 1125 D3).
            let then = next_continuation(self.then_due.iter().copied().enumerate(), now_ms);
            let answer = Some(self.transport.answer_due.min(self.midi.answer_due))
                .filter(|at| *at <= now_ms && then.is_none_or(|(_, then)| *at < then));
            let then_at = answer.or(then.map(|(_, at)| at));
            let next = self
                .due_next(now_ms)
                .filter(|(_, at)| ready(*at))
                .filter(|(_, at)| head_precedes(*at, then_at));
            let answer = answer.filter(|at| ready(*at) && next.is_none());
            let then = then.filter(|(_, at)| ready(*at) && next.is_none() && answer.is_none());
            // The host's process work on the agent's clock (LLP 1133.007 §7),
            // before what the runner itself has due then: it runs, and a jump
            // stops for what it owes to land. Work that stays due once run is
            // not run again in this advance.
            let work = self.work_due().filter(|at| {
                timers
                    && *at <= now_ms
                    && ready(*at)
                    && next.is_none()
                    && then_at.is_none_or(|then| *at < then)
                    && work_spent.is_none_or(|spent| *at > spent)
            });
            if let Some(at) = work {
                self.now_ms = self.now_ms.max(at);
                self.advance_work(at);
                work_spent = Some(at);
                if until_request && self.work_owed() {
                    landed = self.now_ms;
                    stopped_on_request = true;
                    break;
                }
                continue;
            }
            let mut ticket = self.next_ticket;
            let mut change = false;
            let mut authored = true;
            let call_full = remaining.is_none() && receipts.len() == TIMER_FIRE_LIMIT;
            let at_limit = remaining.as_deref().map_or(call_full, |&left| left == 0);
            let result = if let Some(at) = answer {
                authored = false;
                if call_full {
                    return fire_limit(self.now_ms, receipts);
                }
                self.now_ms = self.now_ms.max(at);
                // The transport's first at one time, then MIDI's (LLP 1125 D6).
                if self.transport.answer_due <= at {
                    self.transport.answer_due = f64::INFINITY;
                    let readers = self.transport.readers.clone();
                    self.scheduled(at, |r| r.commit_again(readers, "transport"))
                } else {
                    self.scheduled(at, |r| r.midi_answered())
                }
            } else if let Some((m, at)) = next {
                self.trace_branch("advance/head");
                if then_at.is_some() {
                    self.trace_branch("advance/head-before-then");
                }
                if at_limit {
                    return fire_limit(self.now_ms, receipts);
                }
                self.now_ms = self.now_ms.max(at);
                let result = self.scheduled(at, |r| {
                    let result = r.run_next(m);
                    r.record_ran("queue", r.plan.mutations[m].name, &result);
                    result
                });
                if result.is_err() {
                    self.queues.stopped_on_next = true;
                }
                result
            } else if let Some((m, at)) = then {
                self.trace_branch("advance/then");
                if self.due_next(now_ms).is_some_and(|(_, head)| head == at) {
                    self.trace_branch("advance/tie-then");
                }
                if at_limit {
                    return fire_limit(self.now_ms, receipts);
                }
                self.now_ms = self.now_ms.max(at);
                self.then_due[m] = f64::INFINITY;
                let action = self.plan.mutations[m].then.expect("armed only with a then");
                // A `then` keeps its answer's origin, invocation and causes.
                let (origin, id, causes) = self.then_origin(m);
                let result = self.as_invocation_caused(origin, id, causes, |r| {
                    r.scheduled(at, |r| r.traced_action("then", action, Vec::new(), &[]))
                });
                if result.is_err() {
                    let what = format!(
                        "{} then {}",
                        self.plan.str(self.plan.mutations[m].name),
                        self.plan.str(self.plan.action(action).name)
                    );
                    self.log_outcome(&what, &result);
                }
                result
            } else if let Some(at) = self
                .reorder_deadline()
                .filter(|at| timers && *at <= now_ms && ready(*at))
            {
                authored = false;
                self.now_ms = self.now_ms.max(at);
                // The drop arrived first. Its commit samples its own clock.
                self.sample();
                let result = self.reorder_timeout();
                self.sample();
                ticket = self.next_ticket;
                result
            } else if let Some((t, at)) = reask {
                authored = false;
                if call_full {
                    return fire_limit(self.now_ms, receipts);
                }
                self.now_ms = self.now_ms.max(at);
                self.scheduled(at, |r| r.reask(t))
            } else if let Some(at) = ended {
                // An end that runs `ended=` stays due when the budget is exhausted.
                if self.transport.ended_action(&self.plan).is_some() && at_limit {
                    return fire_limit(self.now_ms, receipts);
                }
                self.now_ms = if live {
                    self.now_ms.max(at)
                } else {
                    self.seek_cutoff(at)
                };
                let Some(action) = self.transport_end() else {
                    continue;
                };
                ticket = self.next_ticket;
                let result = self.scheduled(at, |r| r.run_action(action, Vec::new(), &[]));
                if result.is_err() {
                    let what = format!("ended ({})", self.plan.str(self.plan.action(action).name));
                    self.log_outcome(&what, &result);
                }
                result
            } else if let Some(at) =
                data_at.filter(|at| before_wake(*at) && due.is_none_or(|(_, timer)| *at < timer))
            {
                // The host settles the continuation it hands out.
                self.now_ms = if live { self.now_ms.max(at) } else { at };
                if self.release_data_timers(at) && until_request {
                    landed = self.now_ms;
                    stopped_on_request = true;
                    break;
                }
                continue;
            } else if let Some((i, at)) = due {
                // A change action reads the layout after the preceding receipts.
                if self.plan.timers[i].change && !receipts.is_empty() {
                    return Advanced {
                        receipts,
                        now_ms: self.now_ms,
                        error: None,
                        stopped_on_request: false,
                        needs_apply: true,
                    };
                }
                if at_limit {
                    return fire_limit(self.now_ms, receipts);
                }
                let result = self.run_due_timer(i, at, if live { now_ms } else { at });
                change = self.plan.timers[i].change;
                result
            } else if let Some(at) = wake {
                // The transport's own wake has no action or receipt.
                self.now_ms = if live {
                    self.now_ms.max(at)
                } else {
                    self.seek_cutoff(at)
                };
                self.sample();
                self.transport_wake(self.now_ms);
                continue;
            } else {
                break;
            };
            let receipt = match result {
                Ok(receipt) => receipt,
                Err(error) => return stopped_advance(self.now_ms, receipts, Some(error)),
            };
            if authored {
                if let Some(left) = remaining.as_deref_mut() {
                    *left -= 1;
                }
            }
            receipts.push(Timed {
                at_ms: self.now_ms,
                receipt,
            });
            let requested = until_request && self.next_ticket != ticket;
            if change {
                return Advanced {
                    receipts,
                    now_ms: self.now_ms,
                    error: None,
                    stopped_on_request: requested,
                    needs_apply: true,
                };
            }
            if requested {
                landed = self.now_ms;
                stopped_on_request = true;
                break;
            }
        }
        self.now_ms = if live {
            self.now_ms.max(landed)
        } else {
            landed
        };
        self.advance_work(self.now_ms);
        if self.live_times.due().is_some_and(|due| due <= self.now_ms) {
            match self.tick_live_times() {
                Ok(None) => {}
                Ok(Some(receipt)) => receipts.push(Timed {
                    at_ms: self.now_ms,
                    receipt,
                }),
                Err(error) => return stopped_advance(self.now_ms, receipts, Some(error)),
            }
        }
        if !stopped_on_request {
            let ticket = self.next_ticket;
            match self.tick_presence() {
                Ok(receipt) => receipts.extend(receipt.map(|receipt| Timed {
                    at_ms: self.now_ms,
                    receipt,
                })),
                Err(error) => return stopped_advance(self.now_ms, receipts, Some(error)),
            }
            stopped_on_request = until_request && self.next_ticket != ticket;
        }
        // A polled module source whose period passed (LLP 1133.009 D10 item
        // 7): asked once, at the clock the advance landed on.
        if !stopped_on_request {
            match self.poll() {
                Ok(polled) => receipts.extend(polled.into_iter().map(|receipt| Timed {
                    at_ms: self.now_ms,
                    receipt,
                })),
                Err(error) => return stopped_advance(self.now_ms, receipts, Some(error)),
            }
        }
        if !receipts.is_empty() {
            let line = super::lines::advanced(
                receipts.len(),
                receipts.last().map_or(0, |t| t.receipt.epoch),
            );
            self.log(line);
        }
        // A font axis's frame, after the log: a presented frame each, which
        // the journal does not count.
        let error = match self.tick_text_axes() {
            Ok(receipt) => {
                receipts.extend(receipt.map(|receipt| Timed {
                    at_ms: self.now_ms,
                    receipt,
                }));
                None
            }
            Err(error) => Some(error),
        };
        Advanced {
            receipts,
            now_ms: self.now_ms,
            error,
            stopped_on_request,
            needs_apply: false,
        }
    }

    /// Run a callback scheduled at `at`; on a live clock what it arms takes
    /// its place (D2).
    pub(super) fn scheduled<T>(&mut self, at: f64, run: impl FnOnce(&mut Self) -> T) -> T {
        self.clock.instant = self.clock.sample.is_some().then_some(at);
        let result = run(self);
        self.clock.instant = None;
        result
    }
}

/// The first beat of a timer's phase (beats at `beat + k·interval`) strictly
/// after `t`, and after `beat`. The division can round the count either way,
/// so it is corrected until beat k is after `t` and beat k − 1 is not.
pub(super) fn beat_after(beat: f64, interval: f64, t: f64) -> f64 {
    let mut k = (((t - beat) / interval).floor() + 1.0).max(1.0);
    while k > 1.0 && beat + (k - 1.0) * interval > t {
        k -= 1.0;
    }
    while beat + k * interval <= t {
        k += 1.0;
    }
    beat + k * interval
}

/// Select one due continuation; later ones remain armed until it accepts.
pub fn next_continuation(
    due: impl Iterator<Item = (usize, f64)>,
    now: f64,
) -> Option<(usize, f64)> {
    due.filter(|(_, at)| *at <= now)
        .min_by(|(ia, a), (ib, b)| a.partial_cmp(b).unwrap().then(ia.cmp(ib)))
}

/// A continuation wins an equal-time tie with a waiting head.
pub fn head_precedes(head: f64, continuation: Option<f64>) -> bool {
    continuation.is_none_or(|at| head < at)
}

#[cold]
#[inline(never)]
fn fire_limit(now_ms: f64, receipts: Vec<Timed>) -> Advanced {
    stopped_advance(
        now_ms,
        receipts,
        Some(RunnerError::TimerFireLimit {
            limit: TIMER_FIRE_LIMIT,
        }),
    )
}

#[cold]
#[inline(never)]
fn stopped_advance(now_ms: f64, receipts: Vec<Timed>, error: Option<RunnerError>) -> Advanced {
    Advanced {
        receipts,
        now_ms,
        error,
        stopped_on_request: false,
        needs_apply: false,
    }
}

#[cfg(test)]
mod tests {
    use super::{beat_after, Runner};

    fn retained_timer_visits(retained: usize) -> [usize; 3] {
        use std::fmt::Write;

        let mut source = String::from(
            "component App
  state fired = 0
  action tick
    fired = fired + 1
  task due mount
    after(10, tick)
",
        );
        for row in 0..retained {
            writeln!(
                source,
                "  task retained{row} mount
    after(1000, tick)"
            )
            .unwrap();
        }
        source.push_str(
            r#"  view
    text "timer"
"#,
        );
        let mut runner = Runner::boot(
            contract::compile(&source).unwrap(),
            (),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        assert_eq!(runner.tasks().len(), retained + 1);
        runner.clock.timer_visits = Default::default();
        let started = std::time::Instant::now();
        let step = runner.step_scheduled(10.0, 10.0).unwrap().unwrap();
        let elapsed = started.elapsed();
        assert!(step.result.unwrap().is_some());
        assert_eq!(runner.slot("fired"), Some(&exact_plan::Value::Number(1.0)));
        let visits = &runner.clock.timer_visits;
        let retained_visits = [visits.selection, visits.checkpoint, visits.gates];
        assert_eq!(runner.next_scheduled_due_ms(), Some(1000.0));
        println!(
            "{retained} retained timers: selection {}, checkpoint {}, gates {}, {elapsed:?}",
            retained_visits[0], retained_visits[1], retained_visits[2]
        );
        retained_visits
    }

    #[test]
    fn reading_the_deadline_does_not_record_visits() {
        let source = r#"component App
  state count = 0
  action tick
    count = count + 1
  task first mount
    after(10, tick)
  task second mount
    after(20, tick)
  view
    text "timer""#;
        let mut runner = Runner::boot(
            contract::compile(source).unwrap(),
            (),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let visits = runner.clock.timer_visits.selection;
        assert_eq!(runner.next_scheduled_due_ms(), Some(10.0));
        assert_eq!(runner.next_scheduled_due_ms(), Some(10.0));
        assert_eq!(runner.clock.timer_visits.selection, visits);

        for due in [10.0, 20.0] {
            let step = runner.step_scheduled(due, due + 1.0).unwrap().unwrap();
            assert!(step.result.unwrap().is_some());
        }
        assert_eq!(runner.clock.timer_visits.selection, visits + 2);
        assert_eq!(runner.next_scheduled_due_ms(), None);
        assert_eq!(runner.clock.timer_visits.selection, visits + 2);
    }

    #[test]
    fn measure_scheduled_step_timer_visits() {
        for retained in [8, 64, 512] {
            retained_timer_visits(retained);
        }
    }

    #[test]
    #[ignore = "awaited: selecting and spending one deadline visits zero unchanged timer rows"]
    fn scheduled_step_visits_no_unchanged_timer_rows() {
        let readings = [8, 64, 512].map(retained_timer_visits);
        assert_eq!(readings, [[0; 3]; 3], "selection, checkpoint, gates");
    }

    #[test]
    fn the_next_beat_is_strictly_after_the_time_whatever_the_rounding() {
        assert!(beat_after(1.1, 1.0, 4.1) > 4.1);
        assert_eq!(
            beat_after(74.19, 3.0, 884.1899999999999),
            884.19,
            "the first after, not one past it"
        );
        assert_eq!(beat_after(1000.0, 1000.0, 4500.0), 5000.0);
        assert_eq!(
            beat_after(1000.0, 1000.0, 5000.0),
            6000.0,
            "a beat at the time is not after it"
        );
        assert_eq!(
            beat_after(1000.0, 1000.0, 10.0),
            2000.0,
            "and never the beat itself"
        );
    }
}
