//! The maintenance a session owes for the commits it accepted, LLP 1172.026.004 §5.
use crate::pool::UNIT;
use exact_store_api::{Batch, Refusal, ENTRY_HEADER_BYTES};
use exact_store_web::{Options, Pace};

/// The bytes of maintenance a commit is charged for each byte it took of the bounds of
/// the logs: `BASE`, and one more for each `PER` bytes the store's files held when it
/// last left its rest. `BASE` is the work of the newest level. A flush with a place in
/// the list writes its records alone, at most the 2 MiB at two thirds of their bound; a
/// flush from a full list takes the leading runs of that level with it; and three such
/// runs, each under 8 MiB, are joined behind it, under 24 MiB written in the log the
/// list's places and the bounds leave. The 10 is kept for them: it is what a flush that
/// wrote 10 MiB in the 1 MiB of log past two thirds needed. `PER` is a merge into the
/// oldest run, which is the size of the store and must fit in the log the list and the
/// bounds leave it.
pub(crate) const BASE: u64 = 10;
pub(crate) const PER: u64 = 11 << 20;

/// What a commit refused at a bound of the logs is charged for: a third of the default
/// bound on records, the log a flush is given, so its charge is the flush.
pub(crate) const THIRD: u64 = 1 << 20;

/// The float: the charge of this share of the room the logs have left may stand unpaid,
/// waited for by no commit, behind a commit that took no more than 1 in `SMALL` of
/// `THIRD`, the room two thirds of a bound leaves: 65,536 bytes of the bound on records
/// or 512 entries, which a batch of 100 rows with five entries each is under and a value
/// of 64 KiB is over. The share is one part larger than the cap, so that the commit of
/// that size that crosses two thirds floats whole in the room it leaves. The room is
/// counted in the parts of `Pace::FULL` and is at most the 21,845 parts the first part
/// past two thirds leaves, 1,048,560 bytes, also where a flush has left the logs
/// holding less. So the float is the charge of at most 69,904 bytes of log and of none
/// at the bound, where the flush must have been written. It is read again at each
/// commit, so behind a commit that took more nothing floats, and all that is owed is
/// waited for. What is lent is maintenance not yet written: in a run of commits with no
/// gap a freeze is taken up to 69,904 bytes of arrivals later than with no float.
pub(crate) const FLOAT: u64 = SMALL - 1;
pub(crate) const SMALL: u64 = 16;

/// A light commit: one of at most this many request bytes, which is one unit. An edit
/// is 8 bytes and its key in the request and a batch holds a key once, so it holds at
/// most 434 entries, 256 keys of one byte and 178 of two, and takes at most 55,552
/// bytes of the bounds, under the float's cap of 512 entries. It waits for no
/// call, and its reply for none, while the logs stand at no more than `SHARE` of the
/// bound nearest, whatever is owed: a person's edit beside a catch-up costs its own
/// work. Its charge is owed as any commit's, so past the share, with a sixth of a bound
/// left, it waits as a commit does, and a loop of light commits with no gap is paced
/// there and not refused.
pub(crate) const LIGHT: usize = 4096;
pub(crate) const SHARE: (u64, u64) = (5, 6);

/// The charge of a store at any size before this one grew with the store.
#[cfg(test)]
pub(crate) const FLAT: u64 = 40;

pub(crate) fn rate(size: u64) -> u64 {
    BASE + size / PER
}

/// A debt that is wrong in one way. A release has only `Sound`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Seed {
    #[default]
    Sound,
    /// Charges a commit nothing, so the caller paces maintenance.
    PaysNothing,
    /// Stays owed until maintenance owes nothing, whatever the commit added.
    PaysAll,
    /// Charges `FLAT` at any size, so a small store's commit waits as a large one's.
    Flat,
    /// Charges a commit by its extent alone, whatever its entries take of their bound.
    ByExtent,
    /// A refused call clears the debt and leaves the store at rest.
    RefusalRests,
    /// A commit refused at a bound of the logs owes nothing.
    BusyOwesNothing,
    /// A commit refused at a bound of the logs owes calls while the logs are near it,
    /// however many.
    BusyOwesAll,
    /// A pool step that a file call refused is dropped: its call counts as one that
    /// owes more.
    StepDropped,
    /// A commit refused for its own size, over logs under two thirds of a bound, owes
    /// nothing.
    OwnSizeOwesNothing,
    /// The charge for a byte is read at the first commit and never again, so a store
    /// that grew keeps an empty store's.
    RateOnce,
    /// An accepted commit clears what a refused commit owes.
    CommitClears,
    /// A maintenance call that succeeds after a refused one leaves the worker stopped.
    StaysStopped,
    /// An open owes nothing, whatever its logs hold: the worker waits for its rest.
    OpenOwesNothing,
    /// A call that no commit waited for pays nothing ahead, so a commit behind it waits
    /// for its whole charge with that work already written.
    AheadUnpaid,
    /// Work is in flight behind every commit, a store at rest included: the worker
    /// settles in every pause, and freezes its log at a third of a bound.
    FliesAtRest,
    /// All of what a call wrote with nothing owed is met against the charges behind it,
    /// so a fill with pauses is refused sooner than one with none.
    AheadWhole,
    /// Work stays in flight behind a refused call or a refused pool step: the worker
    /// calls on with no request.
    FliesOn,
    /// No float: a commit waits for all that is owed, as before the float.
    Unfloated,
    /// A float with no bound: no commit waits for a charge while work is in flight.
    FloatUnbounded,
    /// A float counted in commits: the last commit's charge stands, whatever it took.
    FloatByCommits,
    /// A commit of any size floats, one of large values among them.
    FloatsLarge,
    /// A float that does not fall with the room: it stands whole at the bound.
    FloatStands,
    /// A float taken once: behind a commit sent back to back with a floated one nothing
    /// floats, so in a burst one commit of each flight waits for two charges.
    FloatsOnce,
    /// A float of a tenth of the room, where the text says a fifteenth.
    FloatTenth,
    /// A range that leaves a merge owed leaves the debt as it was: the worker waits for
    /// its rest, and each range before it passes the same deletes.
    RangeRests,
    /// No share: a light commit waits for no call wherever the logs stand.
    Unshared,
    /// A held reply waits for what light commits behind it are charged.
    HoldsLight,
    /// A light commit past the share takes no figure while a refused commit's flush
    /// is owed: its reply is posted when that flush is published.
    FlushHolds,
}

/// What a session's maintenance may still have to write. `seen` is the store's pace as
/// last read: what its commits took of the bounds, and the bytes maintenance wrote.
#[derive(Default)]
pub(crate) struct Debt {
    owed: u64,
    /// What a reply is held for: all that was owed above the float when the last commit
    /// that was not light was written, paid down by the calls since. A light commit's
    /// charge is owed and is not waited for: it is added here by the next commit that
    /// is not light, or paid by the calls in the gaps.
    waited: u64,
    /// The last maintenance call owed nothing and the logs have not neared a bound since:
    /// commits are charged nothing, so a burst's first flush is of a whole log, and the
    /// newest level has fewer runs to join. A store just opened is not at rest: a
    /// recovery may have left work.
    resting: bool,
    /// The charge for a byte, read at the first commit and at each one of a store at rest.
    rate: u64,
    /// What a commit refused at a bound of the logs still owes, while they are near it
    /// with `share`, that commit's own part of the bound.
    pressed: u64,
    share: u64,
    /// A maintenance call was refused: the worker makes none until the next commit.
    stopped: bool,
    /// A commit was charged and no call since has owed nothing more, been refused or met
    /// a pool step that was: the work is owed by a threshold, and the worker makes a call
    /// when no request waits.
    flight: bool,
    /// Half of what such calls wrote with nothing owed: the charges behind them are met
    /// from it. The other half is kept, since a freeze taken in a pause holds a commit
    /// less than one taken behind the next commit, and its flush is that much sooner.
    ahead: u64,
    /// What may stand unpaid behind the last commit, waited for by no commit: `FLOAT`.
    float: u64,
    seen: Pace,
    #[cfg(test)]
    pub(crate) seed: Seed,
}

/// Whether the logs, with a batch of `share` parts more, are past two thirds of a bound.
fn near(pace: Pace, share: u64) -> bool {
    3 * (pace.held + share) > 2 * Pace::FULL
}

/// Whether the logs stand at no more than `SHARE` of the bound nearest.
fn under(pace: Pace) -> bool {
    SHARE.1 * pace.held <= SHARE.0 * Pace::FULL
}

/// A batch's part of the bound it takes most of, in parts of `Pace::FULL`: its records of
/// the bytes an open replays, or its entries of the entries.
pub(crate) fn share(batch: &Batch, options: &Options) -> u64 {
    let part = |held: u64, bound: u64| held.saturating_mul(Pace::FULL) / bound.max(1);
    let entry = |(key, value): (&[u8], Option<&[u8]>)| {
        (ENTRY_HEADER_BYTES + key.len() + value.map_or(0, <[u8]>::len)) as u64
    };
    let (bytes, entries) = batch.entries().fold((0, 0), |(bytes, entries), edit| {
        (bytes + entry(edit), entries + 1)
    });
    part(bytes, options.replay_bytes).max(part(entries, options.replay_entries))
}

impl Debt {
    fn seeded(&self, _seed: Seed) -> bool {
        #[cfg(test)]
        return self.seed == _seed;
        #[cfg(not(test))]
        false
    }

    /// After a commit the store accepted, with the bytes its files hold: what it took of
    /// the bounds is charged, less what maintenance wrote inside it under the log's bound.
    /// `bytes` are its request's: a light commit leaves what a held reply waits for as
    /// it stands, and so does one of a light commit's size that leaves the logs past
    /// the share while a figure stands; with none, it takes what is owed above the float.
    pub(crate) fn charge(&mut self, pace: Pace, size: u64, bytes: usize) {
        if (self.resting && !self.seeded(Seed::RateOnce)) || self.rate == 0 {
            self.rate = rate(size);
            #[cfg(test)]
            if self.seed == Seed::Flat {
                self.rate = FLAT;
            }
        }
        let once = self.float > 0 && self.owed > 0 && self.seeded(Seed::FloatsOnce);
        self.resting &= !near(pace, 0);
        self.stopped = false;
        self.flight |= !self.resting || self.seeded(Seed::FliesAtRest);
        // What a refused commit owes stays owed while the logs are near the bound: an
        // accepted one, as an empty strict commit over the bound is, made no room.
        if self.seeded(Seed::CommitClears) {
            self.pressed = 0;
        }
        if !self.resting && !self.seeded(Seed::PaysNothing) {
            // By what the commit took of the bound nearest: its extent, which is at least
            // its records, or its entries where they are the larger share of their bound.
            let entries = pace.shared - self.seen.shared;
            let entries = if self.seeded(Seed::ByExtent) {
                0
            } else {
                entries
            };
            let took = (pace.added - self.seen.added).max(entries);
            let charge = self.rate * took;
            self.float = self.float(pace, took, charge) * u64::from(!once);
            let inside = pace.maintained - self.seen.maintained;
            self.owed = (self.owed + charge).saturating_sub(inside);
            let met = self.owed.min(self.ahead);
            (self.owed, self.ahead) = (self.owed - met, self.ahead - met);
            let small = (1..=LIGHT).contains(&bytes) && !self.seeded(Seed::HoldsLight);
            let waits = self.waited > 0 || (self.pressed > 0 && self.seeded(Seed::FlushHolds));
            if !(small && (under(pace) || waits)) {
                self.waited = self.owed.saturating_sub(self.float);
            }
            self.waited = self.waited.min(self.owed);
        }
        self.seen = pace;
    }

    /// The float behind a commit that `took` so much of the bounds: the charge of 1 in
    /// `FLOAT` of the room the logs have left, in bytes of the bound on records, and of
    /// no more room than two thirds of a bound leaves, whatever a flush has published.
    fn float(&self, pace: Pace, took: u64, _charge: u64) -> u64 {
        let left = Pace::FULL.saturating_sub(pace.held).min(Pace::FULL / 3);
        let room = left * 3 * THIRD / Pace::FULL;
        let (small, float) = (took * SMALL <= THIRD, self.rate * room / FLOAT);
        #[cfg(test)]
        match self.seed {
            Seed::Unfloated => return 0,
            Seed::FloatUnbounded => return u64::MAX,
            Seed::FloatByCommits => return _charge,
            Seed::FloatsLarge => return float,
            Seed::FloatStands if small => return self.rate * THIRD / FLOAT,
            Seed::FloatTenth if small => return self.rate * room / 10,
            _ => {}
        }
        float * u64::from(small)
    }

    /// At an open, with the pace of the store it recovered: where its logs are past two
    /// thirds of a bound a flush is owed, as behind a commit refused there, so the
    /// worker's calls begin behind the open's reply and not at its rest.
    pub(crate) fn open(&mut self, pace: Pace, size: u64) {
        if !self.seeded(Seed::OpenOwesNothing) {
            self.refuse(pace, size, 0);
        }
        self.seen = pace;
    }

    /// After a commit the store answered busy, with the batch's `share` of the bound.
    /// Where the logs with that batch are past two thirds of a bound it is charged a
    /// flush, owed while they are, so the commit sent again finds room where a flush
    /// makes it.
    pub(crate) fn refuse(&mut self, pace: Pace, size: u64, share: u64) {
        let share = if self.seeded(Seed::OwnSizeOwesNothing) {
            0
        } else {
            share
        };
        // A refused commit waits as one that is not light does, where no reply waits.
        if self.waited == 0 {
            self.waited = self.owed.saturating_sub(self.float);
        }
        if near(pace, share) && !self.seeded(Seed::BusyOwesNothing) {
            let rate = if self.rate == 0 {
                rate(size)
            } else {
                self.rate
            };
            (self.pressed, self.share) = (rate * THIRD, share);
            (self.resting, self.stopped) = (false, false);
        }
    }

    /// After a range, with whether maintenance owed work before it: where it owes work
    /// now and did not, the range passed more of a run's deletes than the run may keep
    /// and left its merge down owed. That work is in flight, as behind a charged commit:
    /// the worker makes one call at a time while no request waits, so the ranges that
    /// follow pass those deletes only until the merge is written in the gaps between
    /// them. Nothing is charged, so no commit waits for it. Behind a refused call the
    /// refusal stands: `state` says 0 whatever a range leaves in flight.
    pub(crate) fn read(&mut self, owed: bool, pace: Pace) {
        self.flight |= pace.owes && !owed && !self.seeded(Seed::RangeRests);
    }

    /// After a maintenance call. One that owes more lowers the debt by what it wrote, and
    /// by a unit where it wrote less, so the calls one commit causes are bounded. One
    /// that owes nothing more clears the debt and leaves the store at rest. One that was
    /// refused changes neither: the work is still owed, and the next commit is charged.
    /// So is one whose pool step a file call refused, which `step` says: the origin has
    /// no room for the file the store waits for, and a call more would be refused the same.
    /// A step with no pool file free is no file call's refusal: a take-back frees one. It
    /// ends the calls no request waits for, as it ends a rest.
    pub(crate) fn pay(&mut self, pace: Pace, more: Option<bool>, step: Option<&Refusal>) {
        self.flight &= step.is_none() || self.seeded(Seed::FliesOn);
        let step = step.is_some_and(|refusal| *refusal != Refusal::Busy);
        let more = if step && !self.seeded(Seed::StepDropped) {
            None
        } else {
            more
        };
        if more.is_some() && !self.seeded(Seed::StaysStopped) {
            self.stopped = false;
        }
        let wrote = (pace.maintained - self.seen.maintained).max(UNIT as u64);
        let wrote = if self.seeded(Seed::PaysAll) { 0 } else { wrote };
        match more {
            Some(true) => {
                let free = self.owed == 0 && self.pressed == 0 && self.flight;
                if free && !self.seeded(Seed::AheadUnpaid) {
                    let wrote = pace.maintained - self.seen.maintained;
                    self.ahead += wrote / if self.seeded(Seed::AheadWhole) { 1 } else { 2 };
                }
                self.owed = self.owed.saturating_sub(wrote);
                self.waited = self.waited.saturating_sub(wrote);
                let wrote = if self.seeded(Seed::BusyOwesAll) {
                    0
                } else {
                    wrote
                };
                self.pressed = if near(pace, self.share) {
                    self.pressed.saturating_sub(wrote)
                } else {
                    0
                };
            }
            None if !self.seeded(Seed::RefusalRests) => self.stopped = true,
            _ => {
                (self.owed, self.resting, self.pressed) = (0, true, 0);
                (self.flight, self.ahead, self.waited) = (false, 0, 0);
            }
        }
        self.seen = pace;
    }

    #[cfg(test)]
    pub(crate) fn resting(&self) -> bool {
        self.resting
    }

    /// What a reply held now waits for.
    #[cfg(test)]
    pub(crate) fn waited(&self) -> u64 {
        self.waited
    }

    /// What stands unpaid and is waited for by no commit.
    #[cfg(test)]
    pub(crate) fn lent(&self) -> u64 {
        self.owed.min(self.float)
    }

    /// Whether a commit that is not light waits for a call of the worker's own: what
    /// was owed above the float when the last such commit was written is not yet paid,
    /// or a refused commit's flush is not.
    pub(crate) fn owed(&self) -> bool {
        !self.stopped && (self.waited > 0 || self.pressed > 0)
    }

    /// What the worker is told of a commit of `bytes` request bytes, one whose reply it
    /// holds or one that waits behind that reply, and with no bytes where it asks of
    /// none, which is answered as a commit that is not light: 1 where that commit waits
    /// for a call, 2 where work is in flight that no request waits for, and 0 where the
    /// store is left to its rest.
    pub(crate) fn state(&self, bytes: usize) -> u32 {
        let stopped = self.stopped && !self.seeded(Seed::FliesOn);
        let under = under(self.seen) || self.seeded(Seed::Unshared);
        let light = (1..=LIGHT).contains(&bytes) && under;
        match (self.owed() && !light, self.flight && !stopped) {
            (true, _) => 1,
            (false, true) => 2,
            (false, false) => 0,
        }
    }
}
