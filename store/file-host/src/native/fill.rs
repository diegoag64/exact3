//! Written room ahead of the live log's end (LLP 1172.026.004.002.003 §4).
//!
//! A strict commit's one barrier also commits the allocation of every block it wrote into
//! a hole. On the slower Android phone (ext4), one-row strict commits synced in 6.17 / 9.08
//! / 12.27 ms (p50 / p95 / p99) into the log's unwritten step and in 2.33 / 3.04 / 4.40 ms
//! when its blocks were written with zeros and synced before use. So the worker keeps room
//! past the live log's appended end written and synced, off the reply's path: `AHEAD` bytes
//! once the store has runs or its log has grown, and in a store whose whole history is its
//! log, room that grows with that log from `LEAST`. A fill writes only zeros, past every
//! appended byte. Replay still returns the acknowledged prefix if a cut exposes stale
//! sectors in that tail.
use super::log::{Log, FLOOR_RESERVE, STEP, WAIT};
use super::volume::{opened, Contents, Volume};
use super::*;

/// Ext4 measurements support filling on Linux and Android. Apple uses a full sync
/// and has no reading that justifies its cost.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(super) const AHEAD: u64 = 2 * FILL;
#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub(super) const AHEAD: u64 = 0;
pub(super) const FILL: u64 = 512 << 10;
/// The least room a store keeps: twice what the largest commit that enables fills can
/// take after an idle. A group begins at a unit, so its primary of at most the copy limit
/// and the copy at the next unit take twice the limit; an open after a stop writes the old
/// session's floor first. A fill is owed once half the room is used, so an idle leaves at
/// least half the room and one unit written, and such a commit lands in written room after
/// an idle that follows only copied groups (a wider group suspends fills until it is
/// witnessed). The least that holds is two units less (270,336 B, with nothing to spare
/// after a close or a stop); this keeps those two units.
pub(super) const LEAST: u64 = 2 * (2 * exact_store_web::native::COPY_LIMIT as u64 + FLOOR_RESERVE);

#[derive(Default)]
pub(super) struct Fill {
    /// The session's newest admitted strict group was within the copy limit.
    eligible: bool,
    /// The store's own work came to rest with a fill owed.
    due: bool,
    #[cfg(any(test, feature = "observe"))]
    pub(super) calls: u64,
    #[cfg(any(test, feature = "observe"))]
    pub(super) bytes: u64,
    #[cfg(any(test, feature = "observe"))]
    pub(super) seed: Seed,
}

/// A defect of the fill its checks refuse.
#[cfg(any(test, feature = "observe"))]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Seed {
    #[default]
    None,
    /// No fill: every commit writes into the unwritten step, as before the rule.
    Off,
    /// A store with no runs keeps the room a one-row commit needs, chosen from the common
    /// case and not from the largest group that enables fills.
    CommonRoom,
    /// The fill runs inside the commit that finds its room short, before its reply.
    InCommit,
    /// The fill begins a unit before the appended end, writing zeros over appended bytes.
    OverAppended,
    /// Each fill begins at the appended end, writing again the room already written.
    Refill,
}

impl Volume {
    #[cfg(any(test, feature = "observe"))]
    pub(crate) fn fill_seed(&mut self, seed: Seed) {
        self.fill.seed = seed;
    }
    pub(crate) fn fill_due(&self) -> bool {
        self.fill.due
    }
    pub(crate) fn set_fill_due(&mut self) {
        self.fill.due = true;
    }
    #[cfg(any(test, feature = "observe"))]
    pub(crate) fn fill_seeded(&self) -> Seed {
        self.fill.seed
    }
    pub(crate) fn fill_admitted(&mut self) {
        if AHEAD != 0 {
            self.fill.eligible = self.log(self.live_file()).is_some_and(|l| !l.stream.owes());
        }
    }

    fn ahead(&self) -> u64 {
        #[cfg(any(test, feature = "observe"))]
        if self.fill.seed == Seed::Off {
            return 0;
        }
        AHEAD * u64::from(self.fill.eligible)
    }

    /// The room the live log keeps: `AHEAD` once the store has runs, and until then the
    /// power of two at or above the log's appended end, at least `LEAST`.
    fn fill_room(&self, log: &Log) -> u64 {
        let most = self.ahead();
        if most == 0 || !self.layout.files.is_empty() {
            return most;
        }
        #[allow(unused_mut)]
        let mut least = LEAST;
        #[cfg(any(test, feature = "observe"))]
        if self.fill.seed == Seed::CommonRoom {
            least = 4 * UNIT as u64;
        }
        log.physical.next_power_of_two().clamp(least, most)
    }

    /// The end of the live log's written room, for the checks.
    #[cfg(any(test, feature = "observe"))]
    pub(crate) fn filled(&self) -> u64 {
        self.log(self.live_file()).map_or(0, Log::written_end)
    }

    pub(crate) fn owes_fill(&self) -> bool {
        #[cfg(any(test, feature = "observe"))]
        if self.fill.seed == Seed::InCommit {
            return false;
        }
        self.room_short()
    }

    /// Whether the live log's room is short. A session that has not swept owes the fill as
    /// well: the fill sweeps first, so a store that owes nothing else still runs its first
    /// slice under a burst of light requests.
    pub(crate) fn room_short(&self) -> bool {
        self.log(self.live_file()).is_some_and(|log| {
            let start = log.fill_start();
            let room = self.fill_room(log);
            room != 0
                && !log.fill_refused
                && log.chain().is_none()
                && log.durable == log.physical
                && start < WAIT
                && (log.physical + room).saturating_sub(start) >= room / 2
        })
    }

    /// One optional fill writes zeros within the file's length and beyond every appended
    /// byte. The existing append barriers own durability and the reader's head. The
    /// session's sweep comes first, and its failure is the call's: no zero is written.
    pub(crate) fn fill(&mut self) -> io::Result<bool> {
        self.sweep_once()?;
        let live = self.live_file();
        let ahead = self.log(live).map_or(0, |log| self.fill_room(log));
        let result = self
            .available()
            .and_then(|free| self.fill_range(live, ahead, free));
        if let Err(error) = &result {
            if error.kind() == io::ErrorKind::StorageFull {
                if let Some(entry) = self.files.get_mut(&live) {
                    if let Contents::Log(log) = &mut entry.contents {
                        log.fill_refused = true;
                    }
                }
            }
        }
        let progressed = result.is_ok();
        self.fill.due &= progressed && self.room_short();
        Ok(progressed)
    }

    fn fill_range(&mut self, live: u32, ahead: u64, free: u64) -> io::Result<()> {
        let entry = self.files.get_mut(&live).ok_or(io::ErrorKind::NotFound)?;
        let file = opened(&entry.file, &entry.path)?;
        let Contents::Log(log) = &mut entry.contents else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        #[allow(unused_mut)]
        let mut start = log.fill_start();
        let target = (log.physical + ahead).min(WAIT);
        #[allow(unused_mut)]
        let mut end = (start + FILL).min(target);
        #[cfg(any(test, feature = "observe"))]
        match self.fill.seed {
            Seed::OverAppended => start = log.physical.saturating_sub(UNIT as u64).max(UNIT as u64),
            Seed::Refill => {
                start = log.physical.next_multiple_of(UNIT as u64);
                end = (log.written_end() + FILL).min(WAIT);
            }
            _ => {}
        }
        let zeros = end.min(log.allocated).max(start);
        let count = zeros - start;
        let next = (zeros + FILL).min(target);
        let length = next.next_multiple_of(STEP).max(log.allocated);
        // The recovery copy can add a final group's copy, a floor and the next floor's reserve.
        if count + (length - log.allocated) + log.recovery_reserve() > free {
            return Err(io::ErrorKind::StorageFull.into());
        }
        if count != 0 {
            self.names.optionally(|names| {
                names.try_fill(file, start, count)?;
                names.try_barrier(file)
            })?;
            log.fill_end = zeros;
            #[cfg(any(test, feature = "observe"))]
            {
                self.fill.calls += 1;
                self.fill.bytes += count;
            }
        }
        if length > log.allocated {
            self.names
                .optionally(|names| names.try_resize(file, length))?;
            log.allocated = length;
            entry.length = Some(length);
        }
        Ok(())
    }

    /// The staged log reserves its ordinary allocation, its optional zeros, and space
    /// for recovery on either side of publication.
    pub(super) fn staged_fill(&self, log: &Log, contents: u64) -> u64 {
        if self.ahead() == 0 || self.creating || self.replace_for_record {
            return 0;
        }
        let count = FILL.min(log.allocated.min(WAIT).saturating_sub(contents));
        let recovery = self.log(self.live_file()).map_or(0, Log::recovery_reserve);
        let needed = log.allocated + count + recovery.max(log.recovery_reserve());
        if self.available().is_ok_and(|free| free >= needed) {
            count
        } else {
            0
        }
    }
}

impl Log {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub(super) fn recover_fill_end(&mut self, file: &File) {
        use rustix::fs::{seek, SeekFrom};
        let start = self.fill_start();
        if start < self.allocated.min(WAIT) {
            // The zero tail was already verified. A reported data extent only saves
            // speculative writes. Append durability still comes from ordinary barriers.
            if let Ok(hole) = seek(file, SeekFrom::Hole(start)) {
                let end = hole.min(self.allocated).min(WAIT);
                self.fill_end = end - end % UNIT as u64;
            }
        }
    }

    fn written_end(&self) -> u64 {
        self.fill_end.max(self.durable)
    }

    fn fill_start(&self) -> u64 {
        self.written_end()
            .max(self.physical.next_multiple_of(UNIT as u64))
    }

    fn recovery_reserve(&self) -> u64 {
        let copy = if self.stream.open() {
            exact_store_web::native::COPY_LIMIT as u64 + 2 * UNIT as u64
        } else {
            0
        };
        (self.physical + copy + 2 * FLOOR_RESERVE).next_multiple_of(STEP)
    }
}
