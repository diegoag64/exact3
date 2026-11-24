//! An input that arrives while work is due before it (the timers RFC, D2):
//! that work runs first, then the input, at its arrival. A change action
//! yields for the host to apply its receipt (`needs_apply`), so an input
//! that arrives behind one waits here, held, until its due work settles or
//! spends the arrival's fire budget; [`Runner::timer_due_ms`] counts it, so a
//! wall-clock host advances again at once.
use super::{
    Advanced, Arrival, CommitReceipt, DataSource, Event, Runner, RunnerError, Timed, ViewId,
    MAX_CLOCK_MS, TIMER_FIRE_LIMIT,
};

const _: () = assert!(TIMER_FIRE_LIMIT <= u16::MAX as usize);

/// The front input owns 4,096 successful due fires from its arrival at T.
/// Every advance entry debits that allowance at every cutoff, including before T.
/// Timer actions and continuations debit it. Runner cleanup receipts are free.
/// The input waits for all work due by T, including work a wake arms during
/// the advance. A further due fire at the cap reports `TimerFireLimit` and
/// dispatches the input once at T, before any work its handler arms. Both the
/// handler clock and the input receipt read T. A single-receipt advance yields
/// the last permitted fire alone and reports the limit with dispatch on resume.
/// With an empty queue, a clock advance has its own per-call cap.
pub(super) struct Held {
    input: Input,
    at: f64,
    view: ViewId,
    remaining: u16,
}

enum Input {
    Event(Event, Option<Box<dyn FnOnce(bool) + Send>>),
    Forward,
}

impl<D: DataSource> Runner<D> {
    /// [`Runner::dispatch_at`]'s input, held until the work due by `now_ms`
    /// has run.
    pub(super) fn hold_event(&mut self, view: ViewId, event: Event, now_ms: f64) -> Advanced {
        self.hold_input(view, Input::Event(event, None), now_ms)
    }

    /// Dispatch as [`Runner::dispatch_at`], reporting whether this event committed its
    /// receipt, independently of timer or later host errors. A deferred event owns
    /// the callback until it runs; dropping the runner drops it without calling it.
    /// Hosts can keep imported resources here until the event publishes them.
    pub fn dispatch_at_with_receipt(
        &mut self,
        view: ViewId,
        event: Event,
        now_ms: f64,
        committed: impl FnOnce(bool) + Send + 'static,
    ) -> Advanced {
        self.hold_input(view, Input::Event(event, Some(Box::new(committed))), now_ms)
    }

    /// [`Runner::host_forward_at`]'s input, likewise.
    pub(super) fn hold_forward(&mut self, root: ViewId, now_ms: f64) -> Advanced {
        self.hold_input(root, Input::Forward, now_ms)
    }

    fn hold_input(&mut self, view: ViewId, input: Input, at: f64) -> Advanced {
        if !at.is_finite() || at > MAX_CLOCK_MS {
            return self.advance_due(at, false, true, false, None);
        }
        self.clock.held.push_back(Held {
            input,
            at,
            view,
            remaining: TIMER_FIRE_LIMIT as u16,
        });
        self.run_held(self.seek_cutoff(at), false, false)
    }

    /// When the first held input arrived.
    pub(in crate::runner) fn held_input_due(&self) -> Option<f64> {
        self.clock.held.front().map(|h| h.at)
    }

    #[inline(never)]
    pub(super) fn run_held(&mut self, cutoff: f64, until_request: bool, one: bool) -> Advanced {
        if !cutoff.is_finite() || cutoff > MAX_CLOCK_MS {
            return self.advance_due(cutoff, until_request, true, one, None);
        }
        let mut a = Advanced {
            receipts: Vec::new(),
            now_ms: self.now_ms,
            error: None,
            stopped_on_request: false,
            needs_apply: false,
        };
        while let Some(held) = self.clock.held.front() {
            let (at, mut remaining) = (held.at, held.remaining);
            let arrival = self.seek_cutoff(at);
            let mut release = false;
            let mut limited = false;
            for _ in 0..=TIMER_FIRE_LIMIT {
                // A spent allowance can only settle the arrival or report its limit.
                let due = if remaining == 0 {
                    arrival
                } else {
                    cutoff.min(arrival)
                };
                let step = self.advance_due(due, until_request, true, one, Some(&mut remaining));
                a.receipts.extend(step.receipts);
                let refused = step.error.is_some();
                if let Some(error) = step.error {
                    limited = matches!(error, RunnerError::TimerFireLimit { .. });
                    if limited {
                        a.error = Some(error);
                        release = true;
                        break;
                    }
                    a.error.get_or_insert(error);
                }
                if step.needs_apply || step.stopped_on_request {
                    a.needs_apply = step.needs_apply;
                    a.stopped_on_request = step.stopped_on_request;
                    break;
                }
                if !refused {
                    if due < arrival && remaining == 0 {
                        continue;
                    }
                    release = due >= arrival;
                    break;
                }
            }
            if !release {
                if let Some(held) = self.clock.held.front_mut() {
                    held.remaining = remaining;
                }
                break;
            }
            let Some(held) = self.clock.held.pop_front() else {
                break;
            };
            let (at_ms, ran) = if limited {
                (at, self.at_held_time(at, |r| r.dispatch_held(held)))
            } else {
                let ran = self.dispatch_held(held);
                (at.max(self.now_ms), ran)
            };
            match ran {
                Ok(receipt) => a
                    .receipts
                    .extend(receipt.map(|receipt| Timed { at_ms, receipt })),
                Err(_) if limited => {}
                Err(e) => a.error = Some(e),
            }
            if one || limited {
                a.needs_apply = one && !limited;
                break;
            }
        }
        a.now_ms = self.now_ms;
        a
    }

    #[inline(never)]
    fn dispatch_held(&mut self, held: Held) -> Result<Option<CommitReceipt>, RunnerError> {
        match held.input {
            Input::Event(event, committed) => {
                let result = self.dispatch(held.view, event);
                if let Some(committed) = committed {
                    committed(result.is_ok());
                }
                result.map(Some)
            }
            Input::Forward => self.host_forward(held.view),
        }
    }

    fn at_held_time<T>(&mut self, at: f64, run: impl FnOnce(&mut Self) -> T) -> T {
        let now = std::mem::replace(&mut self.now_ms, at);
        let started = std::mem::replace(&mut self.clock.started, at);
        let arrived = std::mem::replace(&mut self.clock.arrived, Arrival::Held);
        let result = run(self);
        self.clock.arrived = arrived;
        self.clock.started = started;
        self.now_ms = self.now_ms.max(now);
        result
    }
}
