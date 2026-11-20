//! The maintenance a session owes for the commits it accepted, LLP 1172.026.004 §5.
use crate::pool::UNIT;

/// The bytes of maintenance a commit is charged for each byte of extent it added to the
/// log. It covers the window in which a merge into the oldest run must fit in the log the
/// list and the bounds leave it: an oldest run of some 310 MiB at the default levels.
pub(crate) const CHARGE: u64 = 40;

/// A debt that is wrong in one way. A release has only `Sound`.
#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(crate) enum Seed {
    #[default]
    Sound,
    /// Charges a commit nothing, so the caller paces maintenance.
    PaysNothing,
    /// Stays owed until maintenance owes nothing, whatever the commit added.
    PaysAll,
}

/// What a session's maintenance may still have to write. `seen` is the store's `written`
/// as last read: the extent its commits added to the log, and the bytes maintenance wrote.
#[derive(Default)]
pub(crate) struct Debt {
    owed: u64,
    /// The last maintenance call owed nothing and the logs have not neared a bound since:
    /// commits are charged nothing, so a burst's flushes are few, each rewriting the
    /// newest run. A store just opened is not at rest: a recovery may have left work.
    resting: bool,
    seen: (u64, u64),
    #[cfg(test)]
    pub(crate) seed: Seed,
}

impl Debt {
    fn seeded(&self, _seed: Seed) -> bool {
        #[cfg(test)]
        return self.seed == _seed;
        #[cfg(not(test))]
        false
    }

    /// After a commit the store accepted: its extent is charged, less what maintenance
    /// wrote inside it under the log's bound.
    pub(crate) fn charge(&mut self, (added, maintained, near): (u64, u64, bool)) {
        self.resting &= !near;
        if !self.resting && !self.seeded(Seed::PaysNothing) {
            let charge = CHARGE * (added - self.seen.0);
            self.owed = (self.owed + charge).saturating_sub(maintained - self.seen.1);
        }
        self.seen = (added, maintained);
    }

    /// After a maintenance call. A call that owes more lowers the debt by what it wrote,
    /// and by a unit where it wrote less, so the calls one commit causes are bounded. A
    /// call that owes nothing more, or that was refused, clears it and leaves the store
    /// at rest.
    pub(crate) fn pay(&mut self, (added, maintained, _): (u64, u64, bool), more: bool) {
        let wrote = (maintained - self.seen.1).max(UNIT as u64);
        let wrote = if self.seeded(Seed::PaysAll) { 0 } else { wrote };
        let paid = if more { wrote } else { u64::MAX };
        self.owed = self.owed.saturating_sub(paid);
        self.resting = !more;
        self.seen = (added, maintained);
    }

    pub(crate) fn owed(&self) -> bool {
        self.owed > 0
    }
}
