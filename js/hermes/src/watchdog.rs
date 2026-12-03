use crate::ScopedRt;
use exact_js_api::RuntimeFault;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

mod signal;
use signal::{run, Arm, RtPtr, State, TimeoutSignal};
#[cfg(test)]
mod tests;

#[cfg(debug_assertions)]
use std::cell::Cell;

type Signal = (Mutex<State>, Condvar);

/// One optional timeout worker, owned by the engine.
#[derive(Default)]
pub(crate) struct Watchdog {
    worker: Option<Worker>,
    #[cfg(debug_assertions)]
    pub(crate) last_signal: Option<(Instant, Instant)>,
}

impl Watchdog {
    pub(crate) fn new(
        timeout_ms: u64,
        #[cfg(debug_assertions)] starts: &Cell<usize>,
    ) -> Result<Self, RuntimeFault> {
        if timeout_ms == 0 {
            return Ok(Self::default());
        }
        let signal = Arc::new((Mutex::new(State::Idle), Condvar::new()));
        let worker_signal = Arc::clone(&signal);
        let thread = thread::Builder::new()
            .spawn(move || run(&worker_signal))
            .map_err(|error| RuntimeFault::RuntimeError {
                detail: format!("start Hermes watchdog: {error}"),
            })?;
        #[cfg(debug_assertions)]
        starts.set(starts.get() + 1);
        Ok(Self {
            worker: Some(Worker {
                signal,
                thread: Some(thread),
            }),
            ..Self::default()
        })
    }

    pub(crate) fn guard<T>(
        &mut self,
        rt: &ScopedRt<'_>,
        timeout_ms: u64,
        call: impl FnOnce() -> T,
    ) -> Result<(T, bool), RuntimeFault> {
        let Some(worker) = &self.worker else {
            return Ok((call(), false));
        };
        let started_at = Instant::now();
        let deadline = started_at
            .checked_add(Duration::from_millis(timeout_ms))
            .ok_or_else(|| RuntimeFault::RuntimeError {
                detail: "watchdog deadline overflows; reduce the runaway timeout".into(),
            })?;
        let (state, wake) = &*worker.signal;
        *state.lock().unwrap() = State::Armed(Arm {
            rt: RtPtr(rt.0),
            deadline,
            #[cfg(debug_assertions)]
            started_at,
        });
        wake.notify_one();
        let mut armed = Armed(Some(state));
        let answer = call();
        let signal = armed.disarm();
        #[cfg(debug_assertions)]
        {
            self.last_signal = signal.map(|signal| (signal.started_at, signal.fired_at));
        }
        Ok((answer, signal.is_some()))
    }
}

struct Worker {
    signal: Arc<Signal>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        let (state, wake) = &*self.signal;
        *state.lock().unwrap() = State::Shutdown;
        wake.notify_one();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Armed<'a>(Option<&'a Mutex<State>>);

impl Armed<'_> {
    fn disarm(&mut self) -> Option<TimeoutSignal> {
        let mut state = self.0.take()?.lock().unwrap();
        match std::mem::replace(&mut *state, State::Idle) {
            State::TimedOut(signal) => Some(signal),
            _ => None,
        }
    }
}

impl Drop for Armed<'_> {
    fn drop(&mut self) {
        self.disarm();
    }
}
