use super::{Shared, State, ACTIVITY_OPTIMISTIC_ATTEMPTS};
use std::any::Any;
use std::ops::ControlFlow::{self, Break, Continue};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

type ResultValue = Box<dyn Any + Send + Sync>;
type Operation<W> = dyn Fn(&Shared<W>, &mut State<W>) -> ControlFlow<ResultValue, (ResultValue, bool)>
    + Send
    + Sync;

pub(super) struct PendingActivity<W: Send + 'static> {
    identity: Arc<()>,
    frame_helping: AtomicBool,
    apply: Box<Operation<W>>,
}

pub(super) struct ActivityReceipt {
    identity: Arc<()>,
    result: ResultValue,
}

impl<W: Send + 'static> PendingActivity<W> {
    fn receipt<'a>(&self, state: &'a State<W>) -> Option<&'a Arc<ActivityReceipt>> {
        state
            .activity_receipt
            .as_ref()
            .filter(|receipt| Arc::ptr_eq(&receipt.identity, &self.identity))
    }
}

impl<W: Send + 'static> Shared<W> {
    pub(super) fn exchange(&self, current: &Arc<State<W>>, next: State<W>) -> bool {
        #[cfg(test)]
        self.exchanges
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Arc::ptr_eq(
            &self.state.compare_and_swap(current, Arc::new(next)),
            current,
        )
    }

    pub(super) fn pending_activity(&self) -> Option<Arc<PendingActivity<W>>> {
        self.activity_waking
            .load_full()
            .filter(|pending| pending.frame_helping.load(Ordering::Acquire))
            .or_else(|| self.activity_offer.load_full())
    }

    pub(super) fn begin_frame_help(&self) {
        // An already awake frame can expose the operation and drain it even
        // while the publisher is still signalling its wake.
        if let Some(pending) = self.activity_waking.load().as_ref() {
            pending.frame_helping.store(true, Ordering::Release);
        }
    }

    pub(super) fn has_offered_activity(&self, state: &State<W>) -> bool {
        self.pending_activity()
            .is_some_and(|pending| pending.receipt(state).is_none())
    }

    // Only the Activity publishes this slot. A writer that has passed the
    // slot check can win once on the current base. All other writers help
    // commit the operation and its receipt together before exchanging.
    pub(super) fn finish_activity(
        &self,
        pending: &Arc<PendingActivity<W>>,
    ) -> Option<Arc<ActivityReceipt>> {
        loop {
            let current = self.state.load();
            if let Some(receipt) = pending.receipt(&current) {
                return Some(receipt.clone());
            }
            // A helper can resume after the Activity retired this operation.
            let active = self.pending_activity();
            if !active
                .as_ref()
                .is_some_and(|active| Arc::ptr_eq(active, pending))
            {
                return None;
            }
            let mut next = (**current).clone();
            let (result, wake) = match (pending.apply)(self, &mut next) {
                Continue(result) => result,
                Break(result) => {
                    next = (**current).clone();
                    (result, false)
                }
            };
            let receipt = Arc::new(ActivityReceipt {
                identity: pending.identity.clone(),
                result,
            });
            next.activity_receipt = Some(receipt.clone());
            #[cfg(test)]
            if let Some(before_helper_exchange) = self.before_helper_exchange.get() {
                before_helper_exchange(&current);
            }
            if self.exchange(&current, next) {
                if wake {
                    self.signal();
                }
                return Some(receipt);
            }
        }
    }

    pub(super) fn update<T>(&self, change: impl Fn(&mut State<W>) -> T) -> T {
        self.update_after_snapshot(|| {}, |state| Continue(change(state)))
    }

    pub(super) fn update_after_snapshot<T>(
        &self,
        entered: impl FnOnce(),
        change: impl Fn(&mut State<W>) -> ControlFlow<T, T>,
    ) -> T {
        self.update_with(entered, || {}, change)
    }

    pub(super) fn update_with<T>(
        &self,
        entered: impl FnOnce(),
        before_exchange: impl Fn(),
        change: impl Fn(&mut State<W>) -> ControlFlow<T, T>,
    ) -> T {
        let mut current = self.state.load();
        entered();
        loop {
            if let Some(pending) = self.pending_activity() {
                if pending.receipt(&current).is_none() {
                    self.finish_activity(&pending);
                    current = self.state.load();
                    continue;
                }
            }
            let mut next = (**current).clone();
            let result = change(&mut next);
            match result {
                Break(value) if Arc::ptr_eq(&self.state.load(), &current) => return value,
                Continue(value) => {
                    before_exchange();
                    if self.exchange(&current, next) {
                        return value;
                    }
                }
                Break(_) => {}
            }
            current = self.state.load();
        }
    }

    pub(super) fn activity_update<T: Clone + Send + Sync + 'static>(
        &self,
        change: impl Fn(&Self, &mut State<W>) -> ControlFlow<T, (T, bool)> + Send + Sync + 'static,
    ) -> T {
        self.activity_update_with(ACTIVITY_OPTIMISTIC_ATTEMPTS, || {}, || {}, change)
    }

    pub(super) fn activity_update_with<T: Clone + Send + Sync + 'static>(
        &self,
        attempts: usize,
        before_exchange: impl Fn(),
        published: impl FnOnce(),
        change: impl Fn(&Self, &mut State<W>) -> ControlFlow<T, (T, bool)> + Send + Sync + 'static,
    ) -> T {
        for _ in 0..attempts {
            let current = self.state.load();
            let mut next = (**current).clone();
            match change(self, &mut next) {
                Break(value) if Arc::ptr_eq(&self.state.load(), &current) => return value,
                Continue((value, wake)) => {
                    before_exchange();
                    if self.exchange(&current, next) {
                        if wake {
                            self.signal();
                        }
                        return value;
                    }
                }
                Break(_) => {}
            }
        }

        let pending = Arc::new(PendingActivity {
            identity: Arc::new(()),
            frame_helping: AtomicBool::new(false),
            apply: Box::new(move |shared, next| match change(shared, next) {
                Continue((value, wake)) => Continue((Box::new(value), wake)),
                Break(value) => Break(Box::new(value)),
            }),
        });
        // An early consumer can help from the handoff while signal is in
        // progress. By the time the offer is visible, the wake has been sent.
        self.activity_waking.store(Some(pending.clone()));
        self.signal();
        self.activity_offer.store(Some(pending.clone()));
        published();
        self.activity_waking.store(None);
        let receipt = self.finish_activity(&pending).unwrap();
        self.activity_offer.store(None);
        receipt.result.downcast_ref::<T>().unwrap().clone()
    }
}
