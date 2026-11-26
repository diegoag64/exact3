//! Durable collection point edits over the byte store (LLP 1172.026.005).

#![forbid(unsafe_code)]

mod point;
pub mod storage;

use exact_collection_api::{
    Ack, Advance, ApplyReply, Batch, CollectionId, DescriptorError, Durability, Refusal, Resume,
    Row, SourceId, SourceState, Value,
};
use exact_store_api::{Batch as StoreBatch, Refusal as StoreRefusal, Store};
use storage::{head_key, primary_key, read_head, read_primary, state_key};

/// One serialized owner of a partition's store handle. Native callers use an exclusive handle.
pub struct Engine<'a, S> {
    schema: &'a exact_collection_api::Descriptor<'a>,
    store: S,
    maintenance_owed: bool,
    uncertain: bool,
}

enum Prepared {
    Repeated(u64),
    Commit(StoreBatch, Ack),
}

impl<'a, S: Store> Engine<'a, S> {
    pub fn new(
        schema: &'a exact_collection_api::Descriptor<'a>,
        store: S,
    ) -> Result<Self, DescriptorError> {
        schema.validate()?;
        Ok(Self {
            schema,
            store,
            maintenance_owed: false,
            uncertain: false,
        })
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    pub fn into_store(self) -> S {
        self.store
    }

    pub fn resume(&self, source: SourceId) -> Result<Resume, Refusal> {
        self.check_source(source)?;
        let records = self
            .store
            .get_many(&[&head_key(source), &state_key(source)])
            .map_err(definite_refusal)?;
        let [head, state] = records.try_into().map_err(|_| Refusal::DamagedStore)?;
        if head.is_none() && state.is_some() {
            return Err(Refusal::DamagedStore);
        }
        Ok(Resume {
            head: read_head(head)?,
            tokens: state.unwrap_or_default(),
        })
    }

    pub fn lookup(&self, collection: CollectionId, key: &[Value]) -> Result<Option<Row>, Refusal> {
        let collection = self
            .schema
            .collection(collection)
            .map_err(|_| Refusal::WrongCollection)?;
        let primary = primary_key(collection, key)?;
        let value = self.store.get(&primary).map_err(definite_refusal)?;
        read_primary(collection, &primary, value).map(|record| {
            record
                .filter(storage::PrimaryRecord::visible)
                .map(|row| row.body)
        })
    }

    pub fn apply(&mut self, input: &Batch) -> ApplyReply {
        self.apply_inner(input).unwrap_or_else(ApplyReply::Refused)
    }

    /// Service debt between applies, including while no further apply is queued.
    pub fn maintain(&mut self) -> Result<(), Refusal> {
        if self.uncertain {
            return Err(Refusal::LostAuthority);
        }
        if self.maintenance_owed {
            while self.store.maintain().map_err(definite_refusal)? {}
            self.maintenance_owed = false;
        }
        Ok(())
    }

    fn check_source(&self, source: SourceId) -> Result<(), Refusal> {
        self.schema
            .sources
            .iter()
            .any(|row| row.id == source)
            .then_some(())
            .ok_or(Refusal::WrongSource)
    }

    fn begin(&self, input: &Batch) -> Result<(u64, Option<point::Writes>), Refusal> {
        self.check_source(input.source)?;
        let head_key = head_key(input.source);
        let head = read_head(self.store.get(&head_key).map_err(definite_refusal)?)?;
        if input.seq <= head {
            return Ok((head, None));
        }
        let successor = head + 1;
        if input.seq != successor {
            return Err(Refusal::Gap(successor));
        }

        let mut writes = point::Writes::default();
        writes.put(head_key, successor.to_be_bytes().into());
        match &input.state {
            SourceState::Keep => {}
            SourceState::Advance(Advance { expected, next }) => {
                let key = state_key(input.source);
                let prior = self.store.get(&key).map_err(definite_refusal)?;
                if prior.as_deref().unwrap_or_default() != expected {
                    return Err(Refusal::StatePrecondition);
                }
                writes.put(key, next.clone());
            }
        }
        Ok((successor, Some(writes)))
    }

    /// Price the inner packet in completed primary-key groups until it passes the light limit.
    /// A group owns its primary and order keys, so later groups cannot shrink its price.
    pub fn fits_packet(&self, input: &Batch, limit: usize) -> Result<bool, Refusal> {
        let (_, writes) = self.begin(input)?;
        let Some(writes) = writes else {
            return Ok(true);
        };
        let bytes = point::packet_bytes(&writes.finish()?);
        point::fits_packet(self.schema, &self.store, input, limit, bytes)
    }

    fn prepare(&self, input: &Batch) -> Result<Prepared, Refusal> {
        let (successor, writes) = self.begin(input)?;
        let Some(mut writes) = writes else {
            return Ok(Prepared::Repeated(successor));
        };
        let counts = point::stage(self.schema, &self.store, input, &mut writes)?;
        let batch = writes.finish()?;
        Ok(Prepared::Commit(
            batch,
            Ack {
                counts,
                seq: successor,
                durability: input.durability.clone(),
            },
        ))
    }

    fn apply_inner(&mut self, input: &Batch) -> Result<ApplyReply, Refusal> {
        if self.uncertain {
            return Err(Refusal::LostAuthority);
        }
        let (batch, ack) = match self.prepare(input)? {
            Prepared::Repeated(head) => return Ok(ApplyReply::Repeated(head)),
            Prepared::Commit(batch, ack) => (batch, ack),
        };
        self.maintain()?;
        let durability = match input.durability {
            Durability::Strict => exact_store_api::Durability::Strict,
            Durability::Relaxed => exact_store_api::Durability::Relaxed,
        };
        match self.store.commit(&batch, durability) {
            Ok(()) => {
                self.maintenance_owed = true;
                Ok(ApplyReply::Accepted(ack))
            }
            Err(StoreRefusal::HostFailure(_)) => {
                self.uncertain = true;
                Err(Refusal::HostFailure)
            }
            Err(error) => Err(definite_refusal(error)),
        }
    }
}

fn definite_refusal(error: StoreRefusal) -> Refusal {
    match error {
        StoreRefusal::KeyOutOfBounds { .. } | StoreRefusal::ReservedKey => Refusal::WrongKey,
        StoreRefusal::Superseded { .. } => Refusal::LostAuthority,
        StoreRefusal::Busy => Refusal::Busy,
        StoreRefusal::Full => Refusal::Full,
        StoreRefusal::NotAByteStore | StoreRefusal::UnsupportedFormat { .. } => {
            Refusal::IncompatibleStore
        }
        StoreRefusal::BatchOutOfBounds
        | StoreRefusal::HostFailure(_)
        | StoreRefusal::CannotRecover(_) => Refusal::DamagedStore,
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "../tests/model/abort.rs"]
mod abort;
