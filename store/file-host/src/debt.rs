use crate::pool::UNIT;
use exact_store_api::{Batch, Durability, Refusal, ENTRY_HEADER_BYTES, MAX_BATCH_BYTES};
use exact_store_web::native::runs::{APPEND_BYTES, PUBLICATION_CALLS};
use exact_store_web::Options;

pub(crate) const LIGHT_BYTES: u64 = exact_store_web::native::COPY_LIMIT as u64;
pub(crate) const REPLAY_BYTES: u64 = 4 << 20;
const LIGHT_ENTRIES: u64 = 32;
const RECORD_OVERHEAD: u64 = 32;
const REQUEST_COUNT: u64 = 4;
const REQUEST_HEADER: u64 = 8;
pub(crate) const MAX_RECORD: u64 = MAX_BATCH_BYTES as u64 + RECORD_OVERHEAD;
pub(crate) const LIGHT_RECORD: u64 =
    LIGHT_BYTES - REQUEST_COUNT - (REQUEST_HEADER - ENTRY_HEADER_BYTES as u64) + RECORD_OVERHEAD;

pub(crate) fn native_options(mut options: Options) -> Options {
    // The engine's replay ceiling includes the isolated record and its reserved edit.
    options.replay_bytes = options.replay_bytes.max(MAX_RECORD);
    options
}

pub(crate) struct Request {
    pub bytes: u64,
    pub entries: u64,
}

impl Request {
    pub fn measure(batch: &Batch) -> Self {
        batch.entries().fold(
            Self {
                bytes: REQUEST_COUNT,
                entries: 0,
            },
            |mut request, (key, value)| {
                request.bytes += REQUEST_HEADER + (key.len() + value.map_or(0, <[u8]>::len)) as u64;
                request.entries += 1;
                request
            },
        )
    }

    /// The record this request appends to the log: its encoded entries and the record's
    /// framing.
    pub fn record(&self) -> u64 {
        let payload = self.bytes.saturating_sub(REQUEST_COUNT);
        payload.saturating_sub(self.entries * (REQUEST_HEADER - ENTRY_HEADER_BYTES as u64))
            + RECORD_OVERHEAD
    }

    pub fn light(&self) -> bool {
        self.bytes <= LIGHT_BYTES && self.entries <= LIGHT_ENTRIES
    }

    pub fn admit(
        &self,
        (held_records, held_entries, held_extent): (u64, u64, u64),
        options: &Options,
        durability: Durability,
    ) -> Result<(), Refusal> {
        let Some(payload) = self.bytes.checked_sub(REQUEST_COUNT) else {
            return Err(Refusal::BatchOutOfBounds);
        };
        if payload / (REQUEST_HEADER + 1) < self.entries {
            return Err(Refusal::BatchOutOfBounds);
        }
        let encoded = payload - self.entries * (REQUEST_HEADER - ENTRY_HEADER_BYTES as u64);
        if encoded > MAX_BATCH_BYTES as u64 {
            return Err(Refusal::BatchOutOfBounds);
        }
        let record = encoded + RECORD_OVERHEAD;
        let light = self.light();
        // A freeze can pad the bulk record before the next edit reaches the live log.
        let mode = if light {
            durability
        } else {
            Durability::Strict
        };
        let mut wanted = (record, self.entries, charge(record, mode));
        if !light {
            wanted.0 += LIGHT_RECORD;
            wanted.1 += LIGHT_ENTRIES;
            wanted.2 += charge(LIGHT_RECORD, Durability::Strict);
        }
        if wanted.0 > MAX_RECORD
            || wanted.1 > options.replay_entries
            || wanted.2 > options.backpressure_bytes
        {
            return Err(Refusal::BatchOutOfBounds);
        }

        let replay_room = if light {
            held_records.saturating_add(wanted.0) <= native_options(*options).replay_bytes
        } else if wanted.0 > options.replay_bytes {
            held_records == 0
        } else {
            held_records.saturating_add(wanted.0) <= options.replay_bytes
        };
        if !replay_room
            || held_entries.saturating_add(wanted.1) > options.replay_entries
            || held_extent.saturating_add(wanted.2) > options.backpressure_bytes
        {
            return Err(Refusal::Busy);
        }
        Ok(())
    }
}

// Charge framing for the worst starting offset, and strict padding up to one tear unit.
fn charge(record: u64, durability: Durability) -> u64 {
    let unit = UNIT as u64;
    let continuation = size_of::<u64>() as u64;
    record
        + continuation * record.div_ceil(unit - continuation)
        + (unit - 1) * u64::from(durability == Durability::Strict)
}

/// Records committed for each slice owed by work other than a flush.
pub(crate) const SLICE_RECORDS: u64 = 256 << 10;
/// Fractional calls share one denominator even when tables freeze at different sizes.
pub(crate) const CALL_UNITS: u64 = 1 << 32;
/// Light commits, reads and refills served in a row before owed work.
pub(crate) const JUMPS: u32 = 8;
// The closed-loop mixed law keeps p95 at six calls and permits two more
// near the replay bound (LLP 1172.026.004.002.002 §3.3).
const PACE_CALLS: u128 = 6;
const NEAR_PACE_CALLS: u128 = PACE_CALLS + 2;

/// A held bulk request waits for the log's owed fill only while it has waited fewer calls
/// than this, so the fill keeps the reply wait law's six calls (LLP 1172.026.004.002.003 §4).
pub(crate) const FILL_WAITS: u32 = 6;

/// The worker's service on format 2 (LLP 1172.026.004.002.002 §3.3): the slices owed
/// before the next bulk commit, the requests served ahead of them, and a refused
/// request's need for log room. Nothing here refuses a commit.
#[derive(Default)]
pub(crate) struct Service {
    pub owed: u64,
    pub(super) fraction: u64,
    rewrite_priced: bool,
    pub jumped: std::cell::Cell<u32>,
    /// A bulk and a light request refused at the logs' bound, until admitted or withdrawn.
    pub need: [bool; 2],
    /// A waiting record that can fit only after replacing the physical log.
    pub extent: std::cell::Cell<[Option<u64>; 2]>,
    /// A request refused at the space bound, until admitted or withdrawn: the worker runs
    /// slices until it fits.
    pub space: bool,
    /// A bulk request was told to wait since the last slice: it is queued, so a slice that
    /// finds nothing owed is not idle, and the request's reply comes next.
    pub waits: std::cell::Cell<bool>,
    /// The calls made while a bulk request was held, until it is admitted or withdrawn.
    pub held: std::cell::Cell<u32>,
    #[cfg(any(test, feature = "observe"))]
    pub seed: ServiceSeed,
}

/// A defect of the service that its checks refuse.
#[cfg(any(test, feature = "observe"))]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ServiceSeed {
    #[default]
    None,
    /// A bulk commit is refused while debt is owed.
    DebtGate,
    /// A refused request's need for room is not recorded.
    NoNeed,
    /// Requests jump owed work without limit.
    UnlimitedJumps,
    /// Each commit owes one slice, whatever its records.
    OnePerCommit,
    /// A flush is charged as other work, one slice per 256 KiB of records.
    PreviousCharge,
    /// The flush is charged in proportion to records, with no share of rewrite work.
    FlushOnly,
    /// Due rewrites charge their whole share even when it exceeds the pace ceiling.
    UncappedRewrite,
    /// Every owing commit charges at least eight calls.
    EightCalls,
    /// An admitted commit adds no worker charge.
    NoCharge,
    /// No space bound: a bulk commit is admitted whatever the run files hold.
    NoSpaceBound,
    /// An owed witness waits for idle, a freeze or a close: no deadline in work.
    FloorAtIdleOnly,
    /// The witness's deadline counts maintenance in slices among the eight, not in bytes.
    DeadlineInSlices,
    /// Every maintenance slice begins with the floor the live log owes.
    FloorEverySlice,
    /// Each retired file's unlink is followed by a directory sync of its own.
    UnlinkSynced,
    /// The cap on outstanding unlinks lets a fifth file wait, whatever their lengths.
    FifthUnlinked,
    /// Idle and close leave an outstanding unlink uncarried.
    IdleKeepsUnlinked,
    /// The ordinary log threshold interrupts work ahead of a waiting request.
    EagerLogFreeze,
}

impl Service {
    #[cfg(test)]
    pub(super) fn charge_state(&self) -> (u64, u64, bool) {
        (self.owed, self.fraction, self.rewrite_priced)
    }

    pub fn wait_for_extent(&self, request: &Request, waits: bool) {
        let mut extent = self.extent.get();
        extent[usize::from(request.light())] = waits.then(|| request.record());
        self.extent.set(extent);
    }

    pub fn extent_wait(&self) -> Option<u64> {
        self.extent.get().into_iter().flatten().max()
    }

    /// An admitted commit: its need is met, a bulk commit ends a run of jumps, and while
    /// work is owed its records owe slices, twice as many `near` a bound.
    pub fn committed(
        &mut self,
        request: &Request,
        owes: bool,
        near: bool,
        flush_records: Option<u64>,
        (rewrite_calls, list_full): (u64, bool),
        replay_room: u64,
    ) {
        let light = request.light();
        self.wait_for_extent(request, false);
        self.need[usize::from(light)] = false;
        self.space = false;
        if !light {
            self.jumped.set(0);
            self.waits.set(false);
            self.held.set(0);
        }
        if owes {
            #[cfg(any(test, feature = "observe"))]
            if self.seed == ServiceSeed::OnePerCommit {
                self.owed += 1;
                return;
            }
            #[cfg(any(test, feature = "observe"))]
            if self.seed == ServiceSeed::NoCharge {
                return;
            }
            #[cfg(any(test, feature = "observe"))]
            let flush_records = flush_records.filter(|_| self.seed != ServiceSeed::PreviousCharge);
            #[cfg(any(test, feature = "observe"))]
            let rewrite_calls = if matches!(
                self.seed,
                ServiceSeed::FlushOnly | ServiceSeed::PreviousCharge
            ) {
                0
            } else {
                rewrite_calls
            };
            let records = request.record();
            let multiplier = 1 << u8::from(near);
            let unit = u128::from(CALL_UNITS);
            let fallback = u128::from(records.div_ceil(SLICE_RECORDS)) * unit;
            let flush = if let Some(filled) = flush_records {
                // Replacement at a freeze fits in the freeze call. A move without a
                // freeze belongs to extent admission or idle.
                let calls = 1 + filled.div_ceil(APPEND_BYTES) + PUBLICATION_CALLS;
                u128::from(records) * u128::from(calls) * multiplier * unit / u128::from(filled)
            } else {
                fallback * multiplier
            };
            let runway = replay_room / records + 1;
            let rewrite = if rewrite_calls > 0 {
                let flush_calls = 1
                    + flush_records
                        .unwrap_or_else(|| replay_room.max(records))
                        .div_ceil(APPEND_BYTES)
                    + PUBLICATION_CALLS;
                u128::from(rewrite_calls + flush_calls) * unit / u128::from(runway)
            } else {
                0
            };
            let ceiling = if list_full && runway <= 2 {
                NEAR_PACE_CALLS
            } else {
                PACE_CALLS
            };
            // A flush can use a free run slot between merge publications.
            let must_advance = list_full || runway <= 2 || rewrite > PACE_CALLS * unit;
            let capped = rewrite.min(ceiling * unit);
            #[cfg(any(test, feature = "observe"))]
            let capped = if self.seed == ServiceSeed::UncappedRewrite {
                rewrite
            } else {
                capped
            };
            let due = if must_advance && rewrite >= fallback {
                flush.max(capped)
            } else {
                flush
            };
            #[cfg(any(test, feature = "observe"))]
            let due = if self.seed == ServiceSeed::EightCalls {
                flush.max(8 * unit)
            } else {
                due
            };
            let units = due + u128::from(self.fraction);
            self.fraction = (units % unit) as u64;
            self.owed += (units / unit) as u64;
            self.rewrite_priced |= due > flush;
        }
    }

    /// A request refused at the logs' bound: its need for room is owed work.
    pub fn refused(&mut self, request: &Request) {
        #[cfg(any(test, feature = "observe"))]
        if self.seed == ServiceSeed::NoNeed {
            return;
        }
        self.need[usize::from(request.light())] = true;
    }

    /// One worker call pays one owed call. The ordinary charge did not price a read-only
    /// continuation, so such a call keeps its debt when no rewrite charge covers it.
    pub fn sliced(&mut self, more: bool, read_split: bool) {
        self.jumped.set(0);
        self.owed = if more {
            let continuation = u64::from(read_split && !self.rewrite_priced);
            self.owed.saturating_sub(1) + continuation
        } else {
            0
        };
        self.rewrite_priced &= self.owed > 0;
    }

    pub fn needs_room(&self) -> bool {
        self.need.contains(&true)
    }

    /// Whether the worker serves requests: slices owed, or a request waiting for room.
    pub fn serving(&self) -> bool {
        self.owed > 0 || self.needs_room() || self.extent_wait().is_some() || self.space
    }

    /// Whether one more light commit, read or refill goes before owed work: eight in a
    /// row, then an owed slice, or a waiting bulk request where no slice is owed.
    pub fn jump(&self, bulk_waits: bool) -> bool {
        #[cfg(any(test, feature = "observe"))]
        if self.seed == ServiceSeed::UnlimitedJumps {
            return true;
        }
        let owed = self.serving() || bulk_waits;
        if owed && self.jumped.get() >= JUMPS {
            return false;
        }
        self.jumped.set(self.jumped.get() + 1);
        true
    }
}
