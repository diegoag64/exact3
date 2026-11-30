//! The witness an acknowledged uncopied strict group owes (LLP 1172.026.004.002.003 §8).
//! It comes before the worker has served eight requests after the group's reply, reads
//! included, or appended 4 MiB of maintenance after it. The next barrier can cover an
//! ordinary freeze and its preceding group. Replacement covers the old file before its
//! root names the frozen end. Idle and close pay any witness still owed.
use super::volume::{opened, Contents, Volume};
use super::*;
#[cfg(any(test, feature = "observe"))]
use crate::debt::ServiceSeed;

/// Requests served after a reply before its group's witness.
const REQUESTS: u64 = 8;
/// Bytes of maintenance appended after a reply before its group's witness.
const MAINTAINED: u64 = 4 << 20;

/// Why a witness was written, in the order of `Witness::counts`.
#[derive(Clone, Copy)]
enum Cause {
    Deadline = 1,
    Idle,
    /// At the start of a maintenance slice: the seed `FloorEverySlice`.
    Slice,
}

/// The worker's count of what it served and appended while a witness is owed.
#[derive(Default)]
pub(crate) struct Witness {
    window: Option<Window>,
    /// Witnesses written, by cause.
    #[cfg(any(test, feature = "observe"))]
    counts: [u64; 4],
    #[cfg(any(test, feature = "observe"))]
    seed: ServiceSeed,
}

/// One owed witness: the live log and the end its last barrier covered, which name the
/// uncopied group, and the requests served and maintenance appended since its reply.
struct Window {
    debt: (u32, u64),
    requests: u64,
    maintained: u64,
    /// A barrier made the open group's first frame durable: the debt is paid, though the
    /// group stays open.
    paid: bool,
}

impl Volume {
    #[cfg(feature = "observe")]
    pub(crate) fn service_counts(&self) -> (crate::Retired, [u64; 4]) {
        (self.retired().0, self.witness.counts)
    }

    /// The live log's owed witness: the file and the end of the uncopied group.
    fn debt(&self) -> Option<(u32, u64)> {
        let live = self.live_file();
        match self.files.get(&live).map(|e| &e.contents) {
            Some(Contents::Log(l)) if l.stream.owes() => Some((live, l.synced)),
            _ => None,
        }
    }

    /// The window of the owed witness, opened where this debt is first seen; none once paid.
    fn owed(&mut self) -> Option<&mut Window> {
        self.window().filter(|w| !w.paid)
    }

    fn window(&mut self) -> Option<&mut Window> {
        let debt = self.debt();
        let window = &mut self.witness.window;
        if window.as_ref().map(|w| w.debt) != debt {
            *window = debt.map(|debt| Window {
                debt,
                requests: 0,
                maintained: 0,
                paid: false,
            });
        }
        window.as_mut()
    }

    pub(super) fn seeded_with(&self, _seed: &str) -> bool {
        #[cfg(any(test, feature = "observe"))]
        return format!("{:?}", self.witness.seed) == _seed;
        #[cfg(not(any(test, feature = "observe")))]
        false
    }

    /// A request was served: the eighth after a reply pays the witness its group owes. The
    /// reply itself, whose call first sees the debt, is not counted.
    pub fn served(&mut self) -> io::Result<()> {
        let known = self.witness.window.as_ref().map(|w| w.debt);
        let Some(w) = self.owed() else {
            return Ok(());
        };
        w.requests += u64::from(known == Some(w.debt));
        if w.requests >= REQUESTS && !self.seeded_with("FloorAtIdleOnly") {
            return self.witness(Cause::Deadline);
        }
        Ok(())
    }

    /// The engine writes `b` to file `n`. Maintenance appended past 4 MiB pays the witness
    /// first. Log headers and records leave the maintenance byte count unchanged.
    pub(super) fn maintaining(&mut self, n: u32, b: &[u8]) -> io::Result<()> {
        if n == self.live_number() || self.opening {
            return Ok(());
        }
        // A freeze's segment frame follows the group in its file, and the next barrier
        // there witnesses it; a replacement's slot root names the old file's synced end.
        let fresh_log = self.pending.contains(&n) && {
            let mut header = b.get(..16).unwrap_or_default().to_vec();
            change_header(&mut header, 1, 2).ok() == Some(2)
        };
        if fresh_log {
            return Ok(());
        }
        let seeded = self.seeded_with("DeadlineInSlices") || self.seeded_with("FloorAtIdleOnly");
        match self.owed() {
            Some(w) if w.maintained + b.len() as u64 > MAINTAINED && !seeded => {
                self.witness(Cause::Deadline)
            }
            Some(w) => Ok(w.maintained += b.len() as u64),
            None => Ok(()),
        }
    }

    /// A maintenance slice begins and writes no witness. The seeds count it as a request
    /// in place of its bytes, or write the floor at every slice as an earlier design did.
    pub(super) fn slicing(&mut self) -> io::Result<()> {
        if self.seeded_with("FloorEverySlice") && self.owed().is_some() {
            return self.witness(Cause::Slice);
        }
        let in_slices = self.seeded_with("DeadlineInSlices");
        match self.owed() {
            Some(w) if in_slices => {
                w.requests += 1;
                match w.requests >= REQUESTS {
                    true => self.witness(Cause::Deadline),
                    false => Ok(()),
                }
            }
            _ => Ok(()),
        }
    }

    /// The worker reached idle: nothing queued and nothing owed. An owed witness is
    /// written, and an outstanding unlink carried.
    pub fn idle(&mut self) -> io::Result<()> {
        let owed = self.owed().is_some();
        owed.then(|| self.witness(Cause::Idle)).unwrap_or(Ok(()))?;
        self.idle_unlinked()
    }

    /// One barrier on the live log that witnesses its owed group.
    fn witness(&mut self, _cause: Cause) -> io::Result<()> {
        let logical = self.live_logical();
        if let Some(e) = self.files.get_mut(&self.live_file()) {
            if let Contents::Log(l) = &mut e.contents {
                l.witness(opened(&e.file, &e.path)?, &mut self.names, logical)?;
                e.synced = true;
            }
        }
        #[cfg(any(test, feature = "observe"))]
        {
            self.witness.counts[_cause as usize] += 1;
        }
        // A floor pays the debt; a barrier inside the open group pays it while the group stays
        // open.
        if let Some(w) = self.window() {
            w.paid = true;
        }
        Ok(())
    }

    /// Seeds the deadline; answers each log's number, durable end and whether it owes a
    /// witness, and the witnesses written by cause.
    #[cfg(any(test, feature = "observe"))]
    pub fn witnesses(&mut self, seed: Option<ServiceSeed>) -> crate::Witnesses {
        self.witness.seed = seed.unwrap_or(self.witness.seed);
        let logs = self.files.iter().filter_map(|(&n, e)| match &e.contents {
            Contents::Log(l) => Some((n, l.durable, l.stream.owes())),
            _ => None,
        });
        let (retired, unlinked) = self.retired();
        let live = self.live_file();
        let prefix = self
            .segs
            .values()
            .find(|s| s.file == live)
            .map_or(0, |s| s.frame);
        crate::Witnesses {
            live,
            segment: self.live_number(),
            root: self.root.generation,
            extent: self.log(live).map_or(0, |log| log.allocated),
            dead_prefix: prefix,
            live_span: self
                .log(live)
                .map_or(0, |log| log.physical.saturating_sub(prefix)),
            logs: logs.collect(),
            frozen_end: (self.root.end != 0).then_some((self.root.files[0], self.root.end)),
            counts: self.witness.counts,
            retired,
            unlinked,
            filled: self.filled(),
            fills: self.fill.calls,
            fill_bytes: self.fill.bytes,
        }
    }
}
