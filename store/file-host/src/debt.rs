use crate::pool::UNIT;
use exact_store_api::{Batch, Durability, Refusal, ENTRY_HEADER_BYTES, MAX_BATCH_BYTES};
use exact_store_web::Options;

pub(crate) const LIGHT_BYTES: u64 = exact_store_web::native::COPY_LIMIT as u64;
const LIGHT_ENTRIES: u64 = 32;
const RECORD_OVERHEAD: u64 = 32;
const REQUEST_COUNT: u64 = 4;
const REQUEST_HEADER: u64 = 8;
const MAX_RECORD: u64 = MAX_BATCH_BYTES as u64 + RECORD_OVERHEAD;
const LIGHT_RECORD: u64 =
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
