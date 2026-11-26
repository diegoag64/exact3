use super::*;

/// The plan row and arming generation identify a task. The nominal time
/// distinguishes successive beats of the same arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduledSource {
    /// An ordinary timer or a virtual frame.
    Timer {
        /// Task row in the plan.
        row: usize,
        /// Identity of this arming.
        generation: u64,
    },
    /// A timer with a host wait kind.
    Wait {
        /// Waiting task row in the plan.
        row: usize,
        /// Identity of this arming.
        generation: u64,
    },
    /// A gated, keyed or change task.
    Gate {
        /// Gated task row in the plan.
        row: usize,
        /// Identity of this arming.
        generation: u64,
    },
    /// A polled module source.
    Poll {
        /// Module source row in the plan.
        row: usize,
        /// Sequence of this firing's journal record.
        firing: usize,
    },
}

/// The identity of one firing within the runner's current plan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScheduledOccurrence {
    /// The task arm or module source that fired.
    pub source: ScheduledSource,
    /// The original deadline, which identifies a timer beat within its arm.
    pub nominal_ms: f64,
}

/// One attempted callback carries its verdict even when a refusal spent the firing.
#[derive(Debug)]
pub struct ScheduledStep {
    /// Which firing the runner attempted.
    pub occurrence: ScheduledOccurrence,
    /// The clock time the callback read.
    pub observed_ms: f64,
    /// The accepted callback's receipt, if any, or the refusal.
    pub result: Result<Option<CommitReceipt>, RunnerError>,
}

enum Due {
    Timer(usize),
    Poll(usize),
}

impl<D: DataSource> Runner<D> {
    /// Read the attached clock without advancing the runner.
    #[doc(hidden)]
    pub fn read_live_clock(&mut self) -> Option<f64> {
        let sample = (self.clock.sample.as_mut()?)();
        (sample.is_finite() && sample <= MAX_CLOCK_MS).then(|| sample.max(self.now_ms))
    }

    /// Keep one live observation across the commits of a posted input.
    #[doc(hidden)]
    pub fn begin_live_input(
        &mut self,
        recorded: Option<f64>,
        ingress: Option<f64>,
    ) -> Option<(f64, impl FnOnce(&mut Self, bool) + use<D>)> {
        let previous = self.now_ms;
        let replay = recorded.is_some() && !self.clock_live();
        if let Some(recorded) = recorded {
            self.now_ms = self.now_ms.max(recorded);
        } else if self.clock_live() {
            self.sample();
        } else {
            return None;
        }
        if replay {
            self.clock.sample = Some(Box::new(|| 0.));
        }
        let started = std::mem::replace(&mut self.clock.started, self.now_ms);
        let arrived = std::mem::replace(&mut self.clock.arrived, Arrival::Held);
        let instant = std::mem::replace(&mut self.clock.instant, ingress);
        Some((self.now_ms, move |runner: &mut Self, turned: bool| {
            if !turned {
                runner.now_ms = previous;
            }
            runner.clock.started = started;
            runner.clock.arrived = arrived;
            runner.clock.instant = instant;
            if replay {
                runner.clock.sample = None;
            }
        }))
    }

    /// Read the earliest eligible time for [`Self::step_scheduled`].
    /// Reading the deadline leaves the clock, pending work and journal intact.
    pub fn next_scheduled_due_ms(&self) -> Option<f64> {
        #[cfg(test)]
        let timer = if self.clock.timer_visits.seed == AgendaSeed::ScanDeadline {
            self.scan_timer(MAX_CLOCK_MS, true, !self.clock.presenting)
        } else {
            self.scheduled_timer(MAX_CLOCK_MS)
        };
        #[cfg(not(test))]
        let timer = self.scheduled_timer(MAX_CLOCK_MS);
        timer
            .map(|(_, at)| at)
            .into_iter()
            .chain(self.scheduled_polls(MAX_CLOCK_MS).map(|(_, at)| at))
            .reduce(f64::min)
    }

    /// Attempt one eligible timer, virtual frame, capped wait, gate or poll
    /// through the inclusive cutoff. Existing timer ties use idle last,
    /// then nominal time, then row order. Polls run in source row order
    /// after the timers through the cutoff.
    ///
    /// A seek timer runs at its eligible time and a seek poll runs at the
    /// end of the horizon. A live callback sees the supplied observation,
    /// bounded below by its eligibility and the runner's current time. The
    /// host's clock stays unread. A callback can arm work for the next call.
    /// A refused callback spends its firing as an ordinary advance does.
    /// With nothing due, the runner stays where it was.
    pub fn step_scheduled(
        &mut self,
        cutoff_ms: f64,
        observed_ms: f64,
    ) -> Result<Option<ScheduledStep>, RunnerError> {
        if !cutoff_ms.is_finite() || !observed_ms.is_finite() {
            return Err(RunnerError::NonFiniteClock);
        }
        if cutoff_ms > MAX_CLOCK_MS || observed_ms > MAX_CLOCK_MS {
            return Err(RunnerError::ClockOutOfRange);
        }
        let Some((due, at)) = self.scheduled_due(cutoff_ms) else {
            return Ok(None);
        };
        // Keep live repeat and wait semantics while the caller owns observation.
        let clock = self.clock.sample.take();
        let live = clock.is_some();
        let observed_ms = match due {
            Due::Timer(_) if !live => at,
            Due::Timer(_) => observed_ms.max(at).max(self.now_ms),
            Due::Poll(_) if !live => cutoff_ms.max(self.now_ms),
            Due::Poll(_) => observed_ms.max(cutoff_ms).max(self.now_ms),
        };
        if live {
            self.clock.sample = Some(Box::new(|| f64::NAN));
        }
        let (source, nominal_ms, result) = match due {
            Due::Timer(row) => {
                let task = &self.plan.timers[row];
                let generation = self.timers[row].generation;
                let nominal_ms = self.timers[row].next_ms;
                let source = if task.wait != 0 {
                    ScheduledSource::Wait { row, generation }
                } else if task.gated || task.keyed || task.change {
                    ScheduledSource::Gate { row, generation }
                } else {
                    ScheduledSource::Timer { row, generation }
                };
                if live {
                    self.now_ms = observed_ms;
                }
                let cutoff = if live { cutoff_ms } else { at };
                (
                    source,
                    nominal_ms,
                    self.run_due_timer(row, at, cutoff).map(Some),
                )
            }
            Due::Poll(row) => {
                self.now_ms = observed_ms;
                let firing = self.journal_start() + self.journal.len();
                (
                    ScheduledSource::Poll { row, firing },
                    at,
                    self.run_poll_row(row),
                )
            }
        };
        self.clock.sample = clock;
        Ok(Some(ScheduledStep {
            occurrence: ScheduledOccurrence { source, nominal_ms },
            observed_ms,
            result,
        }))
    }

    fn scheduled_due(&self, cutoff_ms: f64) -> Option<(Due, f64)> {
        self.scheduled_timer(cutoff_ms)
            .map(|(row, at)| (Due::Timer(row), at))
            .or_else(|| {
                self.scheduled_polls(cutoff_ms)
                    .next()
                    .map(|(row, at)| (Due::Poll(row), at))
            })
    }

    fn scheduled_timer(&self, cutoff_ms: f64) -> Option<(usize, f64)> {
        self.due_timer(cutoff_ms, !self.wake_stops_timers(), !self.clock.presenting)
    }

    /// Execute a selected timer callback and journal its refusal.
    #[inline]
    pub(super) fn run_due_timer(
        &mut self,
        row: usize,
        execution: f64,
        cutoff: f64,
    ) -> Result<CommitReceipt, RunnerError> {
        let nominal = self.timers[row].next_ms;
        let action = self.plan.timers[row].action;
        let result = self.fire_timer(row, nominal, execution, cutoff, false);
        if result.is_err() {
            let what = format!(
                "timer {} ({})",
                row,
                self.plan.str(self.plan.action(action).name)
            );
            self.log_outcome(&what, &result);
        }
        result
    }
}
