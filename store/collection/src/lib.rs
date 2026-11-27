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

use exact_collection_api::ordered::Map;
use exact_collection_api::{
    Ack, Advance, ApplyReply, Batch, CollectionId, Coverage, Cut, Descriptor, DescriptorError,
    Durability, Refusal, Resume, Row, SourceId, SourceState, Span, Ticket, Value,
};
use exact_store_api::{Batch as StoreBatch, Refusal as StoreRefusal, Store};
use std::cell::{Cell, RefCell};
use storage::{head_key, primary_key, read_head, read_primary, state_key};
use tickets::Tickets;

/// One serialized owner of a partition's store handle. Native callers use an exclusive handle.
pub struct Engine<'a, S> {
    schema: &'a Descriptor<'a>,
    store: S,
    jobs: reclaim::Jobs,
    tickets: RefCell<Tickets>,
    reclaim_steps: u8,
    maintenance_owed: bool,
    uncertain: Cell<bool>,
    window: window::Window,
}

/// The source port borrows the partition for one call under a caller-owned grant.
pub struct SourceGrant<'engine, 'schema, S> {
    engine: &'engine mut Engine<'schema, S>,
    grant: u64,
}

impl<S: Store> SourceGrant<'_, '_, S> {
    pub fn begin_page(&mut self, collection: CollectionId, span: Span) -> Result<Ticket, Refusal> {
        if self.engine.uncertain.get() {
            return Err(Refusal::LostAuthority);
        }
        let (descriptor, source) = self.engine.collection_source(collection)?;
        let keys = coverage::SpanKeys::new(descriptor, &span)?;
        let captured_seq = self.engine.head(source)?;
        let ticket = self.engine.tickets.get_mut().capture(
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
        self.engine.tickets.get_mut().cancel(self.grant, ticket)?;
        self.engine.view_notice(ViewNotice::Tickets);
        Ok(())
    }

    pub fn apply(&mut self, input: &Batch) -> ApplyReply {
        self.engine
            .apply_inner(self.grant, input)
            .unwrap_or_else(ApplyReply::Refused)
    }

    /// Stops when the packet or the work used to classify it exceeds the light budget.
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
            tickets: RefCell::default(),
            reclaim_steps: 0,
            maintenance_owed: true,
            uncertain: Cell::new(false),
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
        self.tickets.get_mut().end(grant);
        self.window.end(Some(grant));
        self.view_notice(ViewNotice::Tickets);
    }

    /// Fence this handle after losing a posted commit reply.
    pub fn lose_reply(&mut self) {
        self.retire_partition();
        self.window.end(None);
    }

    fn fence<T>(&self, result: Result<T, Refusal>) -> Result<T, Refusal> {
        if matches!(result, Err(Refusal::HostFailure)) {
            self.retire_partition();
        }
        result
    }

    fn retire_partition(&self) {
        self.uncertain.set(true);
        self.tickets.borrow_mut().clear();
    }

    /// Reads the committed head and tokens. If fenced, reopen with a new engine before resuming.
    pub fn resume(&self, source: SourceId) -> Result<Resume, Refusal> {
        if self.uncertain.get() {
            return Err(Refusal::LostAuthority);
        }
        self.check_source(source)?;
        let records = self.fence(
            self.store
                .get_many(&[&head_key(source), &state_key(source)])
                .map_err(store_refusal),
        )?;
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
        if self.uncertain.get() {
            return Err(Refusal::LostAuthority);
        }
        let collection = self
            .schema
            .collection(collection)
            .map_err(|_| Refusal::WrongCollection)?;
        let key = primary_key(collection, key)?;
        Ok(self
            .fence(self.lookup_record(collection, &key))?
            .map(|record| record.body))
    }

    fn lookup_record(
        &self,
        collection: &exact_collection_api::Collection<'_>,
        key: &[u8],
    ) -> Result<Option<storage::PrimaryRecord>, Refusal> {
        let value = self.store.get(key).map_err(store_refusal)?;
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
        if self.uncertain.get() {
            return Err(Refusal::LostAuthority);
        }
        let collection = self
            .schema
            .collection(collection)
            .map_err(|_| Refusal::WrongCollection)?;
        self.fence(coverage::at_cut(
            &self.store,
            &self.jobs,
            collection,
            prefix,
            cut,
            before,
        ))
    }

    /// Evicts a span without advancing its source.
    pub fn mark_hole(&mut self, collection: CollectionId, span: &Span) -> Result<(), Refusal> {
        if self.uncertain.get() {
            return Err(Refusal::LostAuthority);
        }
        let descriptor = self
            .schema
            .collection(collection)
            .map_err(|_| Refusal::WrongCollection)?;
        let mut marks = coverage::Marks::default();
        let keys = coverage::SpanKeys::new(descriptor, span)?;
        let mut writes = point::Writes::new(None);
        self.fence(marks.stage(
            &self.store,
            &self.jobs,
            descriptor,
            keys,
            Coverage::Hole,
            None,
            &mut writes,
        ))?;
        let mut tickets = tickets::TicketEdits::default();
        tickets.retire(collection, None);
        self.commit_marks(
            &writes.finish(true)?,
            exact_store_api::Durability::Strict,
            marks.into_jobs(),
            tickets,
        )?;
        self.view_notice(ViewNotice::Mark(collection, span));
        Ok(())
    }

    /// Runs at most one store slice between applies. True means more is owed.
    pub fn maintain(&mut self) -> Result<bool, Refusal> {
        if self.uncertain.get() {
            return Err(Refusal::LostAuthority);
        }
        if self.maintenance_owed {
            let result = self.store.maintain().map_err(store_refusal);
            self.maintenance_owed = self.fence(result)?;
        }
        Ok(self.maintenance_owed)
    }

    fn drain_store(&mut self) -> Result<(), Refusal> {
        loop {
            let result = self.store.maintain().map_err(store_refusal);
            if !self.fence(result)? {
                break;
            }
        }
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
        read_head(self.fence(self.store.get(&head_key(source)).map_err(store_refusal))?)
    }

    fn begin(
        &self,
        input: &Batch,
        limit: Option<usize>,
    ) -> Result<(u64, Option<point::Writes>), Refusal> {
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

        let mut writes = point::Writes::new(limit);
        writes.put(head_key, successor.to_be_bytes().into())?;
        match &input.state {
            SourceState::Keep => {}
            SourceState::Advance(Advance { expected, next }) => {
                let key = state_key(input.source);
                let prior = self.store.get(&key).map_err(store_refusal)?;
                if prior.as_deref().unwrap_or_default() != expected {
                    return Err(Refusal::StatePrecondition);
                }
                writes.payload(next.len())?;
                writes.put(key, next.clone())?;
            }
        }
        Ok((successor, Some(writes)))
    }

    fn fits_packet_for(&self, grant: u64, input: &Batch, limit: usize) -> Result<bool, Refusal> {
        match self.fence(self.prepare(grant, input, Some(limit))) {
            Ok(_) => Ok(true),
            Err(Refusal::OversizeBatch(size)) if size.limit == limit as u64 => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn prepare(
        &self,
        grant: u64,
        input: &Batch,
        limit: Option<usize>,
    ) -> Result<Prepared, Refusal> {
        if self.uncertain.get() {
            return Err(Refusal::LostAuthority);
        }
        let (successor, writes) = self.begin(input, limit)?;
        let Some(mut writes) = writes else {
            return Ok(Prepared::Repeated(successor));
        };
        let tickets = self.tickets.borrow();
        #[cfg(debug_assertions)]
        tickets.visits.set((0, 0));
        let staged = pages::Apply::stage(
            self.schema,
            &self.store,
            &self.jobs,
            &tickets,
            grant,
            input,
            &mut writes,
        )?;
        let batch = writes.finish(staged.has_hole)?;
        Ok(Prepared::Commit(
            batch,
            Ack {
                counts: staged.counts,
                seq: successor,
                durability: input.durability.clone(),
            },
            staged.marks.into_jobs(),
            staged.ticket_edits,
        ))
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn page_visits(&self) -> (usize, usize) {
        self.tickets.borrow().visits.get()
    }

    fn apply_inner(&mut self, grant: u64, input: &Batch) -> Result<ApplyReply, Refusal> {
        let (batch, ack, jobs, tickets) = match self.fence(self.prepare(grant, input, None))? {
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
        self.commit(batch, durability)?;
        tickets.publish(self.tickets.get_mut());
        for (id, new) in jobs {
            self.jobs.get_or_insert(id, Map::new).extend(new);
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
            Err(error) => Err(store_refusal(error)),
        }
    }
}

#[cold]
fn invariant(message: &str) -> ! {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = message;
        core::arch::wasm32::unreachable()
    }
    #[cfg(not(target_arch = "wasm32"))]
    panic!("{message}");
}

fn store_refusal(error: StoreRefusal) -> Refusal {
    match error {
        StoreRefusal::KeyOutOfBounds { .. } | StoreRefusal::ReservedKey => Refusal::WrongKey,
        StoreRefusal::Superseded { .. } => Refusal::LostAuthority,
        StoreRefusal::Busy => Refusal::Busy,
        StoreRefusal::Full => Refusal::Full,
        StoreRefusal::NotAByteStore | StoreRefusal::UnsupportedFormat { .. } => {
            Refusal::IncompatibleStore
        }
        StoreRefusal::HostFailure(_) => Refusal::HostFailure,
        StoreRefusal::BatchOutOfBounds | StoreRefusal::CannotRecover(_) => {
            Refusal::IncompatibleStore
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "../tests/model/abort.rs"]
mod abort;
