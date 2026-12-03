use super::Signal;
use exact_hermes_sys::{exact_hermes_trigger_timeout, ExactHermesRt};
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub(super) struct TimeoutSignal {
    #[cfg(debug_assertions)]
    pub(super) started_at: Instant,
    #[cfg(debug_assertions)]
    pub(super) fired_at: Instant,
    #[cfg(test)]
    pub(super) runtime: usize,
}

#[derive(Clone, Copy)]
pub(super) struct RtPtr(pub(super) *mut ExactHermesRt);

// The armed guard borrows the runtime until disarm acquires the worker's lock.
unsafe impl Send for RtPtr {}

#[derive(Clone, Copy)]
pub(super) struct Arm {
    pub(super) rt: RtPtr,
    pub(super) deadline: Instant,
    #[cfg(debug_assertions)]
    pub(super) started_at: Instant,
}

#[derive(Clone, Copy)]
pub(super) enum State {
    Idle,
    Armed(Arm),
    TimedOut(TimeoutSignal),
    Shutdown,
}

pub(super) fn poll_deadline(state: &mut State, now: Instant) -> Option<Duration> {
    let State::Armed(arm) = *state else {
        unreachable!()
    };
    if arm.deadline > now {
        return Some(arm.deadline - now);
    }
    // Disarm and runtime destruction wait for this call to return.
    unsafe { exact_hermes_trigger_timeout(arm.rt.0) };
    *state = State::TimedOut(TimeoutSignal {
        #[cfg(debug_assertions)]
        started_at: arm.started_at,
        #[cfg(debug_assertions)]
        fired_at: Instant::now(),
        #[cfg(test)]
        runtime: arm.rt.0 as usize,
    });
    None
}

pub(super) fn run((state, wake): &Signal) {
    let mut state = state.lock().unwrap();
    loop {
        match *state {
            State::Shutdown => return,
            State::Idle | State::TimedOut(_) => state = wake.wait(state).unwrap(),
            State::Armed(_) => {
                if let Some(wait) = poll_deadline(&mut state, Instant::now()) {
                    (state, _) = wake.wait_timeout(state, wait).unwrap();
                }
            }
        }
    }
}
