//! What the worker's checks read of its inbox and the mutations they make there: when the
//! thread waits for a post, when the worker is being dropped, a seed, and admission
//! opened early.

use super::{Slots, Worker};
use crate::session_tests::BOUND;
use crate::tests::Seed;
use crate::Posted;

impl<C> Worker<C> {
    pub(crate) fn wait_for_close_callers(&self, count: usize) -> bool {
        let state = self.inbox.lock();
        let (state, _) = self
            .inbox
            .changed
            .wait_timeout_while(state, BOUND, |s| s.close_waiters < count)
            .unwrap();
        state.close_waiters >= count
    }

    /// A wait, within [`BOUND`], until the worker is being dropped; true if it was.
    pub(crate) fn stopping(&self) -> impl Fn() -> bool + Send + 'static
    where
        C: Send + 'static,
    {
        let inbox = self.inbox.clone();
        move || {
            let state = inbox.lock();
            let wait = |s: &mut Slots<Posted<C>>| !s.stop;
            let waited = inbox.changed.wait_timeout_while(state, BOUND, wait);
            !waited.unwrap().1.timed_out()
        }
    }

    /// Wait until the thread waits for a post after `answers` answers; false after
    /// [`BOUND`], a bound that only ends a test that would otherwise hang.
    pub(crate) fn parked_after(&self, answers: usize) -> bool {
        let state = self.inbox.lock();
        let wait = |s: &mut Slots<Posted<C>>| !s.parks.contains(&answers);
        let waited = self.inbox.changed.wait_timeout_while(state, BOUND, wait);
        !waited.unwrap().1.timed_out()
    }

    /// Arm a seed of the worker's own decisions: the join and blocking with slices owed.
    pub(crate) fn seed(&self, seed: Seed) {
        self.inbox.lock().seed = seed;
    }

    /// Whether the calling thread holds the inbox's lock. Another thread holds it only for
    /// a moment, so the lock is tried until it is free; one that stays held for the bound is
    /// the caller's own.
    pub(crate) fn locked(&self) -> impl Fn() -> bool + Send + Sync + 'static
    where
        C: Send + 'static,
    {
        let inbox = self.inbox.clone();
        move || {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while matches!(
                inbox.state.try_lock(),
                Err(std::sync::TryLockError::WouldBlock)
            ) {
                if std::time::Instant::now() >= until {
                    return true;
                }
                std::thread::yield_now();
            }
            false
        }
    }

    /// Place two units under one lock, as two posts the thread finds waiting at one take.
    pub(crate) fn post_both(&self, first: Posted<C>, second: Posted<C>)
    where
        C: Send + 'static,
    {
        use super::ServedWork;
        let mut state = self.inbox.lock();
        for work in [first, second] {
            let kind = work.kind().expect("a unit with a slot");
            state.place(kind, work);
        }
        drop(state);
        self.inbox.changed.notify_all();
    }

    /// How many times the thread rested between idle slices.
    pub(crate) fn rests(&self) -> usize {
        self.inbox.lock().rests
    }

    /// The worker's thread.
    pub(crate) fn thread_id(&self) -> std::thread::ThreadId {
        self.thread
            .as_ref()
            .expect("a running worker")
            .thread()
            .id()
    }

    /// Wait until the thread has ended; false after [`BOUND`].
    pub(crate) fn ended_within(&self, bound: std::time::Duration) -> bool {
        let thread = self.thread.as_ref().expect("a started worker");
        let until = std::time::Instant::now() + bound;
        while !thread.is_finished() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        thread.is_finished()
    }

    /// The seed of early admission: posts are taken before the launch has succeeded.
    pub(crate) fn admit(&self) {
        self.inbox.lock().admitting = true;
    }
}
