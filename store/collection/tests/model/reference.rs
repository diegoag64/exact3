use crate::order::*;
use exact_collection_api::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rows {
    pub live: BTreeMap<LogicalKey, (Presented, u64)>,
    pub intervals: Vec<Span>,
    removed: BTreeMap<LogicalKey, u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub heads: BTreeMap<SourceId, Resume>,
    pub collections: BTreeMap<CollectionId, Rows>,
    pub tickets: BTreeMap<u64, Ticket>,
}

#[derive(Clone, Copy)]
pub enum Commit {
    Accept,
    Abort,
    Busy,
    LoseReply,
    HostFailure { installed: bool },
}

pub struct Reference<'a> {
    pub schema: &'a Descriptor<'a>,
    pub grant: u64,
    pub state: State,
    nonce: u64,
    frozen: Option<Batch>,
}

impl<'a> Reference<'a> {
    pub fn new(schema: &'a Descriptor<'a>, grant: u64) -> Self {
        let heads = schema
            .sources
            .iter()
            .map(|s| {
                (
                    s.id,
                    Resume {
                        head: 0,
                        tokens: vec![],
                    },
                )
            })
            .collect();
        let collections = schema
            .collections
            .iter()
            .map(|c| (c.id, Rows::default()))
            .collect();
        Self {
            schema,
            grant,
            state: State {
                heads,
                collections,
                tickets: BTreeMap::new(),
            },
            nonce: 0,
            frozen: None,
        }
    }

    pub fn resume(&self, source: SourceId) -> Result<&Resume, Refusal> {
        self.state.heads.get(&source).ok_or(Refusal::WrongSource)
    }

    pub fn collection(&self, id: CollectionId) -> Result<&'a Collection<'a>, Refusal> {
        self.schema
            .collections
            .iter()
            .find(|c| c.id == id)
            .ok_or(Refusal::WrongCollection)
    }

    pub fn source(&self, id: CollectionId) -> Result<SourceId, Refusal> {
        self.schema
            .sources
            .iter()
            .find(|s| s.collections.contains(&id))
            .map(|s| s.id)
            .ok_or(Refusal::WrongCollection)
    }

    pub fn lookup(&self, id: CollectionId, key: Key) -> Result<Option<&Presented>, Refusal> {
        let collection = self.collection(id)?;
        if !projection(collection, &key, collection.primary.iter().copied()) {
            return Err(Refusal::WrongKey);
        }
        Ok(self.state.collections[&id]
            .live
            .get(&LogicalKey(key))
            .map(|(row, _)| row))
    }

    pub fn begin(&mut self, collection: CollectionId, span: Span) -> Result<Ticket, Refusal> {
        if self.frozen.is_some() {
            return Err(Refusal::LostAuthority);
        }
        let source = self.source(collection)?;
        if !valid_span(self.collection(collection)?, &span) {
            return Err(Refusal::WrongSpan);
        }
        self.nonce = self.nonce.checked_add(1).ok_or(Refusal::Exhausted)?;
        let ticket = Ticket {
            grant: self.grant,
            source,
            collection,
            span,
            captured_seq: self.resume(source)?.head,
            nonce: self.nonce,
        };
        self.state.tickets.insert(ticket.nonce, ticket.clone());
        Ok(ticket)
    }

    pub fn cancel(&mut self, ticket: &Ticket) -> Result<(), Refusal> {
        if self.state.tickets.get(&ticket.nonce) != Some(ticket) {
            return Err(Refusal::StaleTicket);
        }
        self.state.tickets.remove(&ticket.nonce);
        prune(&mut self.state);
        Ok(())
    }

    pub fn recover(&mut self, grant: u64) -> Option<(Batch, Resume)> {
        let batch = self.frozen.take()?;
        self.grant = grant;
        let resume = self.state.heads[&batch.source].clone();
        Some((batch, resume))
    }

    pub fn apply(&mut self, batch: Batch) -> ApplyReply {
        self.apply_with(batch, Commit::Accept)
    }

    pub fn apply_with(&mut self, batch: Batch, commit: Commit) -> ApplyReply {
        self.stage(batch, commit)
            .unwrap_or_else(ApplyReply::Refused)
    }

    fn stage(&mut self, batch: Batch, commit: Commit) -> Result<ApplyReply, Refusal> {
        if self.frozen.is_some() {
            return Err(Refusal::LostAuthority);
        }
        let resume = self.resume(batch.source)?;
        if resume.head == u64::MAX && batch.seq == 0 {
            return Err(Refusal::Exhausted);
        }
        if batch.seq <= resume.head {
            return Ok(ApplyReply::Repeated(resume.head));
        }
        let next = resume.head.checked_add(1).ok_or(Refusal::Exhausted)?;
        if batch.seq != next {
            return Err(Refusal::Gap(next));
        }
        let tokens = match &batch.state {
            SourceState::Keep => resume.tokens.clone(),
            SourceState::Advance(Advance { expected, next }) if *expected == resume.tokens => {
                next.clone()
            }
            SourceState::Advance(_) => return Err(Refusal::StatePrecondition),
        };
        let mut state = self.state.clone();
        let mut counts = Counts {
            inserted: 0,
            edited: 0,
            moved: 0,
            identical: 0,
            absent: 0,
        };
        let mut holes = Vec::new();
        for Delta { collection, edit } in &batch.deltas {
            if self.source(*collection)? != batch.source {
                return Err(Refusal::WrongCollection);
            }
            let c = self.collection(*collection)?;
            let rows = state.collections.get_mut(collection).unwrap();
            match edit {
                DeltaEdit::Put(row) => {
                    let row = attach(c, row.clone())?;
                    put(rows, row, next, &mut counts);
                }
                DeltaEdit::Remove(key) => {
                    if !projection(c, key, c.primary.iter().copied()) {
                        return Err(Refusal::WrongKey);
                    }
                    let key = LogicalKey(key.clone());
                    if rows.live.remove(&key).is_none() {
                        counts.absent += 1;
                    }
                    if state.tickets.values().any(|t| t.collection == *collection) {
                        stamp(rows, key, next);
                    }
                }
                DeltaEdit::Replace(page) => {
                    let t = &page.ticket;
                    if t.collection != *collection || t.source != batch.source {
                        return Err(Refusal::WrongPage);
                    }
                    if state.tickets.get(&t.nonce) != Some(t) || t.grant != self.grant {
                        return Err(Refusal::StaleTicket);
                    }
                    replace(c, rows, page, &mut counts)?;
                    state.tickets.retain(|_, peer| {
                        peer.collection != *collection || !intersects(c, &t.span, &peer.span)
                    });
                }
                DeltaEdit::Mark(Mark { span, coverage }) => {
                    if !valid_span(c, span) {
                        return Err(Refusal::WrongSpan);
                    }
                    match coverage {
                        Coverage::Loaded => {
                            load(c, rows, span, true);
                            state.tickets.retain(|_, t| {
                                t.collection != *collection || !intersects(c, span, &t.span)
                            });
                        }
                        Coverage::Hole => {
                            load(c, rows, span, false);
                            holes.push((c, span));
                            state.tickets.retain(|_, t| t.collection != *collection);
                        }
                    }
                }
            }
            prune(&mut state);
        }
        for (c, span) in holes {
            state
                .collections
                .get_mut(&c.id)
                .unwrap()
                .live
                .retain(|_, (row, _)| !contains(c, span, &row.at.position));
        }
        state
            .heads
            .insert(batch.source, Resume { head: next, tokens });
        match commit {
            Commit::Accept => {
                self.state = state;
                Ok(ApplyReply::Accepted(Ack {
                    seq: next,
                    durability: batch.durability,
                    counts,
                }))
            }
            Commit::Abort => Err(Refusal::Aborted),
            Commit::Busy => Err(Refusal::Busy),
            Commit::LoseReply | Commit::HostFailure { .. } => {
                if matches!(
                    commit,
                    Commit::LoseReply | Commit::HostFailure { installed: true }
                ) {
                    self.state = state;
                }
                self.state.tickets.clear();
                prune(&mut self.state);
                self.frozen = Some(batch);
                Err(if matches!(commit, Commit::LoseReply) {
                    Refusal::LostReply
                } else {
                    Refusal::HostFailure
                })
            }
        }
    }
}

fn put(rows: &mut Rows, row: Presented, seq: u64, counts: &mut Counts) {
    let key = LogicalKey(row.at.identity.key.clone());
    match rows.live.insert(key, (row.clone(), seq)) {
        None => counts.inserted += 1,
        Some((old, _)) if old.at.position != row.at.position => counts.moved += 1,
        Some((old, _)) if old.row != row.row => counts.edited += 1,
        Some(_) => counts.identical += 1,
    }
}

fn stamp(rows: &mut Rows, key: LogicalKey, seq: u64) {
    let previous = rows.removed.entry(key).or_default();
    *previous = (*previous).max(seq);
}

fn prune(state: &mut State) {
    for (id, rows) in &mut state.collections {
        let oldest = state
            .tickets
            .values()
            .filter(|ticket| ticket.collection == *id)
            .map(|ticket| ticket.captured_seq)
            .min();
        rows.removed
            .retain(|_, seq| oldest.is_some_and(|capture| *seq > capture));
    }
}

fn replace(
    c: &Collection<'_>,
    rows: &mut Rows,
    page: &Page,
    counts: &mut Counts,
) -> Result<(), Refusal> {
    let Page {
        ticket,
        served_position: _,
        rows: served,
    } = page;
    let mut supplied = BTreeSet::new();
    let capture = ticket.captured_seq;
    for row in served {
        let row = attach(c, row.clone())?;
        let key = LogicalKey(row.at.identity.key.clone());
        if !contains(c, &ticket.span, &row.at.position) || !supplied.insert(key.clone()) {
            return Err(Refusal::WrongPage);
        }
        if rows
            .live
            .get(&key)
            .is_some_and(|(_, stamp)| *stamp > capture)
            || rows.removed.get(&key).is_some_and(|stamp| *stamp > capture)
        {
            continue;
        }
        put(rows, row, capture, counts);
    }
    let omitted: Vec<_> = rows
        .live
        .iter()
        .filter(|(key, (row, stamp))| {
            *stamp <= capture
                && !supplied.contains(key)
                && contains(c, &ticket.span, &row.at.position)
        })
        .map(|(key, _)| key.clone())
        .collect();
    for key in omitted {
        rows.live.remove(&key);
        stamp(rows, key, capture);
    }
    load(c, rows, &ticket.span, true);
    Ok(())
}

fn load(c: &Collection<'_>, rows: &mut Rows, span: &Span, loaded: bool) {
    let mut intervals = Vec::new();
    for old in rows.intervals.drain(..) {
        if !intersects(c, &old, span) {
            intervals.push(old);
            continue;
        }
        if cut_cmp(c, &old.lo, &span.lo).is_lt() {
            intervals.push(Span {
                prefix: old.prefix.clone(),
                lo: old.lo,
                hi: span.lo.clone(),
            });
        }
        if cut_cmp(c, &span.hi, &old.hi).is_lt() {
            intervals.push(Span {
                prefix: old.prefix,
                lo: span.hi.clone(),
                hi: old.hi,
            });
        }
    }
    if loaded {
        intervals.push(span.clone());
    }
    rows.intervals = intervals;
}
