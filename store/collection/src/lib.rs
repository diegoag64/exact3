//! Durable collection edits and coverage over the byte store (LLP 1172.026.005).

#![forbid(unsafe_code)]

mod coverage;
mod pages;
mod point;
mod reclaim;
pub mod storage;
pub use window::View;
mod tickets;
mod window;

use exact_collection_api::{
    Ack, Advance, ApplyReply, Batch, CollectionId, Coverage, Cut, DeltaEdit, Descriptor,
    DescriptorError, Durability, Refusal, Resume, Row, SourceId, SourceState, Span, Ticket, Value,
};
use exact_store_api::{Batch as StoreBatch, Refusal as StoreRefusal, Store};
use storage::{head_key, primary_key, read_head, read_primary, state_key};
use tickets::Tickets;

/// One serialized owner of a partition's store handle. Native callers use an exclusive handle.
pub struct Engine<'a, S> {
    schema: &'a Descriptor<'a>,
    store: S,
    jobs: reclaim::Jobs,
    tickets: Tickets,
    reclaim_steps: u8,
    maintenance_owed: bool,
    uncertain: bool,
    window: window::Window,
}

/// The source port borrows the partition for one call under a caller-owned grant.
pub struct SourceGrant<'engine, 'schema, S> {
    engine: &'engine mut Engine<'schema, S>,
    grant: u64,
}

impl<S: Store> SourceGrant<'_, '_, S> {
    pub fn begin_page(&mut self, collection: CollectionId, span: Span) -> Result<Ticket, Refusal> {
        if self.engine.uncertain {
            return Err(Refusal::LostAuthority);
        }
        let (descriptor, source) = self.engine.collection_source(collection)?;
        let keys = coverage::SpanKeys::new(descriptor, &span)?;
        let captured_seq = self.engine.head(source)?;
        let ticket = self.engine.tickets.capture(
            Ticket {
                grant: self.grant,
                source,
                collection,
                span,
                captured_seq,
                nonce: 0,
            },
            keys,
        )?;
        self.engine.view_notice(ViewNotice::Tickets);
        Ok(ticket)
    }

    pub fn cancel_page(&mut self, ticket: &Ticket) -> Result<(), Refusal> {
        self.engine.tickets.cancel(self.grant, ticket)?;
        self.engine.view_notice(ViewNotice::Tickets);
        Ok(())
    }

    pub fn apply(&mut self, input: &Batch) -> ApplyReply {
        self.engine
            .apply_inner(self.grant, input)
            .unwrap_or_else(ApplyReply::Refused)
    }

    pub fn fits_packet(&self, input: &Batch, limit: usize) -> Result<bool, Refusal> {
        self.engine.fits_packet_for(self.grant, input, limit)
    }
}

trait ViewObserver: std::any::Any + Send + Sync {
    fn notice(&mut self, schema: &Descriptor<'_>, tickets: &Tickets, input: ViewNotice<'_>);
}

enum ViewNotice<'a> {
    Commit(&'a Batch, &'a StoreBatch, u64),
    Mark(CollectionId, &'a Span),
    Tickets,
}

enum Prepared {
    Repeated(u64),
    Commit(StoreBatch, Ack, reclaim::Jobs, tickets::TicketEdits),
}

impl<'a, S: Store> Engine<'a, S> {
    pub fn new(schema: &'a Descriptor<'a>, store: S) -> Result<Self, DescriptorError> {
        schema.validate()?;
        let jobs = reclaim::load(schema, &store)
            .map_err(|(id, error)| DescriptorError::OpenStore(id, error.remedy()))?;
        Ok(Self {
            schema,
            store,
            jobs,
            tickets: Tickets::default(),
            reclaim_steps: 0,
            maintenance_owed: false,
            uncertain: false,
            window: Default::default(),
        })
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    pub fn into_store(self) -> S {
        self.store
    }

    /// Use the owner’s grant identifier, fresh across reopened handles.
    pub fn source_grant(&mut self, grant: u64) -> SourceGrant<'_, 'a, S> {
        SourceGrant {
            engine: self,
            grant,
        }
    }

    /// The owner stops posting under the ended grant and calls this to retire its tickets.
    pub fn end_grant(&mut self, grant: u64) {
        self.tickets.end(grant);
        self.window.end(Some(grant));
        self.view_notice(ViewNotice::Tickets);
    }

    /// Fence this handle after losing a posted commit reply.
    pub fn lose_reply(&mut self) {
        self.uncertain = true;
        self.tickets.clear();
        self.window.end(None);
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
        if self.uncertain {
            return Err(Refusal::LostAuthority);
        }
        let collection = self
            .schema
            .collection(collection)
            .map_err(|_| Refusal::WrongCollection)?;
        let key = primary_key(collection, key)?;
        Ok(self
            .lookup_record(collection, &key)?
            .map(|record| record.body))
    }

    fn lookup_record(
        &self,
        collection: &exact_collection_api::Collection<'_>,
        key: &[u8],
    ) -> Result<Option<storage::PrimaryRecord>, Refusal> {
        let value = self.store.get(key).map_err(definite_refusal)?;
        let Some(record) = read_primary(collection, key, value)? else {
            return Ok(None);
        };
        let generation = coverage::at_row(&self.store, &self.jobs, collection, &record.position)?;
        Ok((generation == record.generation).then_some(record))
    }

    /// Reads coverage immediately before or from a cut in the committed partition.
    pub fn coverage(
        &self,
        collection: CollectionId,
        prefix: &[Value],
        cut: &Cut,
        before: bool,
    ) -> Result<Coverage, Refusal> {
        if self.uncertain {
            return Err(Refusal::LostAuthority);
        }
        let collection = self
            .schema
            .collection(collection)
            .map_err(|_| Refusal::WrongCollection)?;
        coverage::at_cut(&self.store, &self.jobs, collection, prefix, cut, before)
    }

    /// Evicts a span without advancing its source.
    pub fn mark_hole(&mut self, collection: CollectionId, span: &Span) -> Result<(), Refusal> {
        if self.uncertain {
            return Err(Refusal::LostAuthority);
        }
        let descriptor = self
            .schema
            .collection(collection)
            .map_err(|_| Refusal::WrongCollection)?;
        let mut marks = coverage::Marks::default();
        let keys = coverage::SpanKeys::new(descriptor, span)?;
        marks.stage(
            &self.store,
            &self.jobs,
            descriptor,
            keys,
            Coverage::Hole,
            None,
        )?;
        let mut tickets = tickets::TicketEdits::default();
        tickets.retire(&self.tickets, collection, None);
        let mut writes = point::Writes::default();
        let jobs = marks.finish(&mut writes)?;
        self.commit_marks(
            &writes.finish_light()?,
            exact_store_api::Durability::Strict,
            jobs,
            tickets,
        )?;
        self.view_notice(ViewNotice::Mark(collection, span));
        Ok(())
    }

    pub fn apply(&mut self, input: &Batch) -> ApplyReply {
        self.source_grant(0).apply(input)
    }

    /// Service debt between applies, including while no further apply is queued.
    pub fn maintain(&mut self) -> Result<(), Refusal> {
        if self.uncertain {
            return Err(Refusal::LostAuthority);
        }
        if self.maintenance_owed {
            self.drain_store()?;
        }
        Ok(())
    }

    fn drain_store(&mut self) -> Result<(), Refusal> {
        while self.store.maintain().map_err(definite_refusal)? {}
        self.maintenance_owed = false;
        Ok(())
    }

    fn collection_source(
        &self,
        id: CollectionId,
    ) -> Result<(&exact_collection_api::Collection<'_>, SourceId), Refusal> {
        let source = self
            .schema
            .sources
            .iter()
            .find(|source| source.collections.contains(&id))
            .ok_or(Refusal::WrongCollection)?
            .id;
        self.schema
            .collection(id)
            .map(|collection| (collection, source))
            .map_err(|_| Refusal::WrongCollection)
    }

    fn check_source(&self, source: SourceId) -> Result<(), Refusal> {
        self.schema
            .sources
            .iter()
            .any(|row| row.id == source)
            .then_some(())
            .ok_or(Refusal::WrongSource)
    }

    fn head(&self, source: SourceId) -> Result<u64, Refusal> {
        read_head(
            self.store
                .get(&head_key(source))
                .map_err(definite_refusal)?,
        )
    }

    fn begin(&self, input: &Batch) -> Result<(u64, Option<point::Writes>), Refusal> {
        self.check_source(input.source)?;
        let head_key = head_key(input.source);
        let head = self.head(input.source)?;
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

    /// Prices point groups up to the light limit. Span edits share the apply preparation.
    pub fn fits_packet(&self, input: &Batch, limit: usize) -> Result<bool, Refusal> {
        self.fits_packet_for(0, input, limit)
    }

    fn fits_packet_for(&self, grant: u64, input: &Batch, limit: usize) -> Result<bool, Refusal> {
        if self.uncertain {
            return Err(Refusal::LostAuthority);
        }
        if input
            .deltas
            .iter()
            .any(|delta| matches!(delta.edit, DeltaEdit::Mark(_) | DeltaEdit::Replace(_)))
        {
            return Ok(match self.prepare(grant, input)? {
                Prepared::Repeated(_) => true,
                Prepared::Commit(batch, _, _, _) => point::packet_bytes(&batch) <= limit,
            });
        }
        let (_, writes) = self.begin(input)?;
        let Some(writes) = writes else {
            return Ok(true);
        };
        let bytes = point::packet_bytes(&writes.finish()?);
        point::fits_packet(self.schema, &self.store, &self.jobs, input, limit, bytes)
    }

    fn prepare(&self, grant: u64, input: &Batch) -> Result<Prepared, Refusal> {
        #[cfg(debug_assertions)]
        self.tickets.visits.set((0, 0));
        let (successor, writes) = self.begin(input)?;
        let Some(mut writes) = writes else {
            return Ok(Prepared::Repeated(successor));
        };
        let staged = pages::Apply::stage(
            self.schema,
            &self.store,
            &self.jobs,
            &self.tickets,
            grant,
            input,
            &mut writes,
        )?;
        let jobs = staged.marks.finish(&mut writes)?;
        let batch = if staged.has_hole {
            writes.finish_light()?
        } else {
            writes.finish()?
        };
        Ok(Prepared::Commit(
            batch,
            Ack {
                counts: staged.counts,
                seq: successor,
                durability: input.durability.clone(),
            },
            jobs,
            staged.ticket_edits,
        ))
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn page_visits(&self) -> (usize, usize) {
        self.tickets.visits.get()
    }

    fn apply_inner(&mut self, grant: u64, input: &Batch) -> Result<ApplyReply, Refusal> {
        if self.uncertain {
            return Err(Refusal::LostAuthority);
        }
        let (batch, ack, jobs, tickets) = match self.prepare(grant, input)? {
            Prepared::Repeated(head) => return Ok(ApplyReply::Repeated(head)),
            Prepared::Commit(batch, ack, jobs, tickets) => (batch, ack, jobs, tickets),
        };
        let durability = match input.durability {
            Durability::Strict => exact_store_api::Durability::Strict,
            Durability::Relaxed => exact_store_api::Durability::Relaxed,
        };
        self.commit_marks(&batch, durability, jobs, tickets)?;
        self.view_notice(ViewNotice::Commit(input, &batch, ack.seq));
        Ok(ApplyReply::Accepted(ack))
    }

    fn commit_marks(
        &mut self,
        batch: &StoreBatch,
        durability: exact_store_api::Durability,
        jobs: reclaim::Jobs,
        tickets: tickets::TicketEdits,
    ) -> Result<(), Refusal> {
        self.maintain()?;
        self.commit(batch, durability)?;
        tickets.publish(&mut self.tickets);
        for (id, new) in jobs {
            self.jobs.entry(id).or_default().extend(new);
        }
        Ok(())
    }

    fn commit(
        &mut self,
        batch: &StoreBatch,
        durability: exact_store_api::Durability,
    ) -> Result<(), Refusal> {
        match self.store.commit(batch, durability) {
            Ok(()) => {
                self.maintenance_owed = true;
                Ok(())
            }
            Err(StoreRefusal::HostFailure(_)) => {
                self.lose_reply();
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
