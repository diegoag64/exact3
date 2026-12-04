use crate::encoding::{IdError, MAX_OBJECT_ID};
use exact_game_core::Owner;
use exact_game_data::KeyMap;

/// Metadata bound to one registered GPU ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdRecord {
    pub id: u32,
    pub producer: String,
    pub owner: Owner,
    pub opaque: bool,
}

#[derive(Clone, Debug)]
struct Range {
    producer: String,
    base: u32,
    capacity: u32,
    next: u32,
}

/// Disjoint per-producer ID range registry preventing two producers from
/// colliding on the same object ID and tracking translucent looks honestly.
#[derive(Default)]
pub struct ProducerIdTable {
    ranges: Vec<Range>,
    records: KeyMap<u64, IdRecord>,
    translucent_owners: Vec<Owner>,
}

impl ProducerIdTable {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reserves a disjoint ID range `[base .. base + capacity)` for `producer`.
    /// `base` must be `>= 1` and `base + capacity - 1 <= MAX_OBJECT_ID`.
    pub fn reserve_producer(
        &mut self,
        producer: impl Into<String>,
        base: u32,
        capacity: u32,
    ) -> Result<(), IdError> {
        let producer = producer.into();
        if base == 0 || capacity == 0 {
            return Err(IdError::ZeroId);
        }
        let end = base
            .checked_add(capacity)
            .ok_or(IdError::IdOverflow(u32::MAX))?;
        if end - 1 > MAX_OBJECT_ID {
            return Err(IdError::IdOverflow(end - 1));
        }
        for existing in &self.ranges {
            let ex_end = existing.base + existing.capacity;
            if base < ex_end && existing.base < end {
                return Err(IdError::OverlappingBase { producer, base });
            }
        }
        self.ranges.push(Range {
            producer,
            base,
            capacity,
            next: base,
        });
        Ok(())
    }

    /// Registers one look record under `producer` and returns its allocated `u32` ID.
    /// Translucent looks (`opaque == false`) are tracked explicitly so readback
    /// audits refuse opaque pixel attribution on them.
    pub fn register(&mut self, producer: &str, owner: Owner, opaque: bool) -> Result<u32, IdError> {
        let Some(range) = self.ranges.iter_mut().find(|r| r.producer == producer) else {
            return Err(IdError::RangeExhausted {
                producer: producer.to_string(),
            });
        };
        if range.next >= range.base + range.capacity {
            return Err(IdError::RangeExhausted {
                producer: producer.to_string(),
            });
        }
        let id = range.next;
        range.next += 1;
        if !opaque {
            self.translucent_owners.push(owner.clone());
        }
        self.records.set(
            u64::from(id),
            IdRecord {
                id,
                producer: producer.to_string(),
                owner,
                opaque,
            },
        );
        Ok(id)
    }

    pub fn get(&self, id: u32) -> Option<&IdRecord> {
        self.records.get(u64::from(id))
    }

    pub fn has_translucent(&self, predicate: impl Fn(&Owner) -> bool) -> bool {
        self.translucent_owners.iter().any(predicate)
    }
}
