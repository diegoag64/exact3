use crate::{
    coverage::{self, Marks, SpanKeys},
    point::{self, Point, PutEffect, Rows, Writes},
    reclaim::Jobs,
    storage::{order_key, order_prefix, primary_from_position, visit_order},
    tickets::{TicketEdits, Tickets},
};
use exact_collection_api::ordered::Set;
use exact_collection_api::{
    Batch, Collection, Counts, Coverage, DeltaEdit, Descriptor, Page, Position, Refusal, Row,
};
use exact_store_api::{Bound, Range, Store};

pub(crate) struct Apply<'a, S> {
    store: &'a S,
    jobs: &'a Jobs,
    tickets: &'a Tickets,
    pub(crate) ticket_edits: TicketEdits,
    pub(crate) marks: Marks,
    pub(crate) counts: Counts,
    pub(crate) has_hole: bool,
    puts: Vec<(&'a Collection<'a>, Position, PutEffect)>,
    rows: Rows,
}

impl<'a, S: Store> Apply<'a, S> {
    pub(crate) fn stage(
        schema: &'a Descriptor<'a>,
        store: &'a S,
        jobs: &'a Jobs,
        tickets: &'a Tickets,
        grant: u64,
        input: &Batch,
        writes: &mut Writes,
    ) -> Result<Self, Refusal> {
        let mut stage = Self {
            store,
            jobs,
            tickets,
            ticket_edits: TicketEdits::default(),
            marks: Marks::default(),
            counts: Counts::default(),
            has_hole: false,
            puts: Vec::new(),
            rows: Rows::new(),
        };
        for delta in &input.deltas {
            writes.visit()?;
            let collection = schema
                .bound(input.source, delta.collection)
                .map_err(|_| Refusal::WrongCollection)?;
            match &delta.edit {
                DeltaEdit::Put(row) => {
                    stage.point(put(collection, row, writes)?, input.seq, writes)?
                }
                DeltaEdit::Remove(key) => {
                    let point = Point::remove(collection, key)?;
                    stage.ticket_edits.record(
                        tickets,
                        delta.collection,
                        point.key.clone(),
                        input.seq,
                    );
                    stage.point(point, input.seq, writes)?;
                }
                DeltaEdit::Mark(mark) => {
                    let span = SpanKeys::new(collection, &mark.span)?;
                    let hole = mark.coverage == Coverage::Hole;
                    stage
                        .ticket_edits
                        .retire(delta.collection, (!hole).then_some(&span));
                    stage.marks.stage(
                        store,
                        jobs,
                        collection,
                        span,
                        mark.coverage.clone(),
                        None,
                        writes,
                    )?;
                    stage.has_hole |= hole;
                }
                DeltaEdit::Replace(page) => {
                    if page.ticket.collection != delta.collection
                        || page.ticket.source != input.source
                    {
                        return Err(Refusal::WrongPage);
                    }
                    stage.ticket_edits.validate(tickets, grant, &page.ticket)?;
                    stage.replace(collection, page, writes)?;
                }
            }
        }
        for (collection, position, effect) in stage.puts.drain(..) {
            if !stage.has_hole || !stage.marks.hides(collection, &position) {
                effect.add(&mut stage.counts);
            }
        }
        Ok(stage)
    }

    fn point(
        &mut self,
        point: Point<'a, '_>,
        stamp: u64,
        writes: &mut Writes,
    ) -> Result<(), Refusal> {
        let collection = point.collection;
        if let Some((position, effect)) = point.apply(
            self.store,
            self.jobs,
            stamp,
            &mut self.rows,
            writes,
            &mut self.counts,
        )? {
            self.puts.push((collection, position, effect));
        }
        Ok(())
    }

    fn replace(
        &mut self,
        collection: &'a Collection<'a>,
        page: &Page,
        writes: &mut Writes,
    ) -> Result<(), Refusal> {
        let ticket = &page.ticket;
        let span = SpanKeys::new(collection, &ticket.span)?;
        self.ticket_edits.retire(collection.id, Some(&span));
        let hi = span.hi.clone();
        let prefix = span.prefix.clone();
        let mut runs = Vec::new();
        self.marks.stage(
            self.store,
            self.jobs,
            collection,
            span.clone(),
            Coverage::Loaded,
            Some(&mut runs),
            writes,
        )?;
        let mut supplied = Set::new();
        let capture = ticket.captured_seq;
        for row in &page.rows {
            writes.visit()?;
            let point = Point::put(collection, row)?;
            let (_, position) = point
                .put
                .as_ref()
                .unwrap_or_else(|| crate::invariant("page put"));
            let at = collection
                .position_key(position)
                .map_err(|_| Refusal::WrongPage)?;
            if !position.order.starts_with(&ticket.span.prefix)
                || at < span.lo
                || at >= span.hi
                || !supplied.add(point.key.clone())
            {
                return Err(Refusal::WrongPage);
            }
            let old = point::gather(self.store, &mut self.rows, collection, &point.key)?;
            let newer_live = match old {
                Some(row) if row.stamp > capture => {
                    coverage::at_row(self.store, self.jobs, collection, &row.position)?
                        == row.generation
                }
                _ => false,
            };
            if !newer_live
                && !self
                    .ticket_edits
                    .protected(self.tickets, collection.id, &point.key, capture)
            {
                check_payload(row, writes)?;
                self.point(point, capture, writes)?;
            }
        }
        for (i, (lo, generation)) in runs.iter().enumerate() {
            let hi = runs.get(i + 1).map_or(&hi, |(cut, _)| cut);
            let prefix = order_prefix(collection.id, &prefix, *generation);
            let lower = [prefix.as_slice(), lo].concat();
            let upper = [prefix.as_slice(), hi].concat();
            let bounds = (
                Bound::Included(lower.as_slice()),
                Bound::Excluded(upper.as_slice()),
            );
            let staged = writes.orders(bounds);
            let store = self.store;
            let mut omit = |order: &[u8]| {
                writes.visit()?;
                let position = order
                    .strip_prefix(prefix.as_slice())
                    .ok_or(Refusal::DamagedStore)?;
                let key = primary_from_position(collection, position)?;
                if supplied.contains(&key) {
                    return Ok(());
                }
                if let Some(row) = point::gather(self.store, &mut self.rows, collection, &key)? {
                    let current = order_key(collection, &row.position, row.generation)
                        .map_err(|_| Refusal::DamagedStore)?;
                    if row.stamp <= capture && order == current {
                        self.ticket_edits
                            .record(self.tickets, collection.id, key.clone(), capture);
                        self.point(
                            Point {
                                collection,
                                key,
                                put: None,
                            },
                            capture,
                            writes,
                        )?;
                    }
                }
                Ok(())
            };
            visit_order(
                store,
                Range {
                    lo: bounds.0,
                    hi: bounds.1,
                    limit: usize::MAX,
                    reverse: false,
                },
                &mut omit,
            )?;
            for order in staged {
                omit(&order)?;
            }
        }
        Ok(())
    }
}

fn put<'a, 'row>(
    collection: &'a Collection<'a>,
    row: &'row Row,
    writes: &Writes,
) -> Result<Point<'a, 'row>, Refusal> {
    check_payload(row, writes)?;
    Point::put(collection, row)
}

fn check_payload(row: &Row, writes: &Writes) -> Result<(), Refusal> {
    use exact_collection_api::Value;
    writes.payload(
        row.fields
            .iter()
            .map(|field| match field {
                Value::Bytes(bytes) => bytes.len(),
                Value::Text(text) => text.len(),
                _ => 0,
            })
            .sum(),
    )
}
