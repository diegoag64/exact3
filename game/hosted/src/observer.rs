//! Development instruments of a hosted world: the tick observer (N14) and, in
//! a debug build, its work counters and the seeded faults its checks refuse.

use crate::{session_refusal, HostedWorld};
use exact_game_host::Refusal;
use exact_game_session::Session;
#[cfg(debug_assertions)]
use {
    exact_game_host::Occupancy,
    std::{cell::Cell, rc::Rc},
};

/// A completed tick. Index 1 is the first tick of a fresh world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickSample {
    pub tick_index: u64,
    pub duration_ns: u64,
    pub hash: Option<u64>,
}

/// What the observer and the frame did: each named request the observer
/// looked at, and each frame encoded.
#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkCounters {
    pub observer_visits: u64,
    pub frame_encodes: u64,
}

struct Observer {
    named: std::vec::IntoIter<u64>,
    report: Box<dyn FnMut(TickSample)>,
}

#[derive(Default)]
pub(super) struct Dev {
    observer: Option<Observer>,
    #[cfg(debug_assertions)]
    work: Option<Rc<Cell<WorkCounters>>>,
    #[cfg(debug_assertions)]
    linear_skip: bool,
    #[cfg(debug_assertions)]
    occupancy_fault: bool,
    #[cfg(debug_assertions)]
    restored: usize,
}

impl HostedWorld {
    /// Observe each individual tick and hash the state only at the named indices.
    pub fn observe(
        &mut self,
        ticks: impl IntoIterator<Item = u64>,
        report: impl FnMut(TickSample) + 'static,
    ) {
        let mut ticks: Vec<_> = ticks.into_iter().collect();
        ticks.sort_unstable();
        ticks.dedup();
        self.dev.observer = Some(Observer {
            named: ticks.into_iter(),
            report: Box::new(report),
        });
    }

    /// Count, into `counters`, the observer's visits and the frames encoded.
    #[cfg(debug_assertions)]
    pub fn observe_work(&mut self, counters: Rc<Cell<WorkCounters>>) {
        self.dev.work = Some(counters);
    }

    /// Seeds an observer that steps over skipped requests one at a time, which
    /// the bound on its visits refuses.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn seed_linear_observer_history(&mut self) {
        self.dev.linear_skip = true;
    }

    /// Seeds a frame that keeps counting a restored save's inputs after they ran.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn seed_restored_occupancy_fault(&mut self) {
        self.dev.occupancy_fault = true;
    }
}

impl Dev {
    /// Runs one tick, timing its simulation step when a tick is observed.
    pub(super) fn advance(&self, session: &mut Session) -> Result<Option<u64>, Refusal> {
        if self.observer.is_some() {
            return Ok(Some(session.advance_timed(1).map_err(session_refusal)?));
        }
        session.advance(1).map_err(session_refusal)?;
        Ok(None)
    }

    /// Reports a completed tick timed by `advance`. Its next request is looked
    /// at once; requests a cold restore skipped are found by binary search.
    #[inline(never)]
    pub(super) fn observe(
        &mut self,
        session: &mut Session,
        duration_ns: Option<u64>,
    ) -> Result<(), Refusal> {
        let (Some(observer), Some(duration_ns)) = (self.observer.as_mut(), duration_ns) else {
            return Ok(());
        };
        let tick_index = session
            .next_tick()
            .expect("a completed tick has a live world")
            .0;
        let mut visits = 1;
        let named = observer.named.as_slice();
        if named.first().is_some_and(|&tick| tick < tick_index) {
            let mut skipped = |tick: &u64| {
                visits += 1;
                *tick < tick_index
            };
            #[cfg(debug_assertions)]
            let skip = match self.linear_skip {
                true => named.iter().take_while(|tick| skipped(tick)).count(),
                false => named.partition_point(&mut skipped),
            };
            #[cfg(not(debug_assertions))]
            let skip = named.partition_point(&mut skipped);
            observer.named.nth(skip - 1);
        }
        #[cfg(debug_assertions)]
        count(&self.work, |counts| counts.observer_visits += visits);
        #[cfg(not(debug_assertions))]
        let _ = visits;
        let hash = if observer.named.as_slice().first() == Some(&tick_index) {
            observer.named.next();
            Some(session.hash().map_err(session_refusal)?)
        } else {
            None
        };
        (observer.report)(TickSample {
            tick_index,
            duration_ns,
            hash,
        });
        Ok(())
    }

    #[cfg(debug_assertions)]
    pub(super) fn encoded(&self) {
        count(&self.work, |counts| counts.frame_encodes += 1);
    }

    #[cfg(debug_assertions)]
    pub(super) fn restored(&mut self, entries: usize) {
        self.restored = entries;
    }

    /// The seeded fault adds a restored save's inputs to every report after
    /// they ran; otherwise the first frame that runs a tick forgets them.
    #[cfg(debug_assertions)]
    pub(super) fn report(&mut self, ticks: u64, occupancy: &mut Occupancy) {
        if ticks == 0 {
            return;
        }
        if self.occupancy_fault && self.restored > 0 {
            occupancy.entries = occupancy.entries.saturating_add(self.restored);
        } else {
            self.restored = 0;
        }
    }
}

#[cfg(debug_assertions)]
fn count(work: &Option<Rc<Cell<WorkCounters>>>, add: impl FnOnce(&mut WorkCounters)) {
    if let Some(cell) = work {
        let mut counts = cell.get();
        add(&mut counts);
        cell.set(counts);
    }
}
