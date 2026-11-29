//! Boundary doubles test builds use to fail any one fallible native call of the submission
//! and presentation paths, by kind and index, or to hold the fence's value below a submission.
use super::*;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
};

/// A fallible native call of the submission and presentation paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Call {
    /// Resetting a list's allocator and the list, before recording.
    Begin,
    /// Closing a recorded list.
    Close,
    /// Executing a closed list.
    Execute,
    Present,
    Signal,
    /// The frame-latency wait of an acquisition.
    Acquire,
    Resize,
    /// A wait for a fence value.
    Wait,
    /// Signalling the queue again at teardown or recovery.
    Requeue,
}

/// The call armed to fail, the calls of each kind made since it was armed, and whether the
/// armed one was made.
#[derive(Default)]
pub struct Failure {
    armed: Cell<Option<(Call, u32)>>,
    made: RefCell<BTreeMap<Call, u32>>,
    hit: Cell<bool>,
}

impl Context {
    /// Counts one `call`, and says whether it is the one armed to fail.
    pub fn failing(&self, call: Call) -> bool {
        let mut made = self.failure.made.borrow_mut();
        let count = made.entry(call).or_default();
        let index = *count;
        *count += 1;
        let hit = self.failure.armed.get() == Some((call, index));
        if hit {
            self.failure.hit.set(true);
        }
        hit
    }

    /// Fails the `index`th call of `call` from now on, counting from zero.
    pub fn arm(&self, call: Call, index: u32) {
        self.failure.made.borrow_mut().clear();
        self.failure.hit.set(false);
        self.failure.armed.set(Some((call, index)));
    }

    /// Disarms the failure and says whether the armed call was made.
    pub fn disarm(&self) -> bool {
        self.failure.armed.set(None);
        self.failure.hit.get()
    }

    /// Holds the fence's value read at the boundary at `value`, or releases it.
    pub fn hold(&self, value: Option<u64>) {
        self.held.set(value);
    }
}
