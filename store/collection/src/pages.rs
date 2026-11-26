use crate::{
    coverage::{self, Marks, SpanKeys},
    definite_refusal,
    point::{self, Point, Rows, Writes},
    reclaim::Jobs,
    storage::{order_key, order_prefix, primary_from_position},
    tickets::{TicketEdits, Tickets},
};
use exact_collection_api::{
    Batch, Collection, Counts, Coverage, DeltaEdit, Descriptor, Page, Refusal,
};
use exact_store_api::{Bound, Range, Store};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct Apply<'a, S> {
    store: &'a S,
    jobs: &'a Jobs,
    tickets: &'a Tickets,
    pub(crate) ticket_edits: TicketEdits,
    pub(crate) marks: Marks,
    pub(crate) counts: Counts,
    pub(crate) has_hole: bool,
    rows: Rows,
}

impl<'a, S: Store> Apply<'a, S> {
    pub(crate) fn stage(
        schema: &Descriptor<'_>,
        store: &'a S,
        jobs: &'a Jobs,
        tickets: &'a Tickets,
        grant: u64,
        input: &Batch,
        writes: &mut Writes,
    ) -> Result<Self, Refusal> {
        let points = point::points(schema, input)?;
        let mut stage = Self {
            store,
            jobs,
            tickets,
            ticket_edits: TicketEdits::default(),
            marks: Marks::default(),
            counts: Counts::default(),
            has_hole: false,
            rows: Rows::new(),
        };
        point::gather(
            store,
            &mut stage.rows,
            points.iter().map(|p| (p.key.as_slice(), p.collection)),
        )?;
        if input
            .deltas
            .iter()
            .any(|delta| matches!(delta.edit, DeltaEdit::Replace(_)))
        {
            writes.orders = Some(BTreeSet::new());
        }
        let mut points = points.into_iter();
        for delta in &input.deltas {
            match &delta.edit {
                DeltaEdit::Put(_) | DeltaEdit::Remove(_) => {
                    let point = points.next().expect("validated point");
                    if point.put.is_none() {
                        stage.ticket_edits.record(
                            tickets,
                            delta.collection,
                            point.key.clone(),
                            input.seq,
                        );
                    }
                    stage.point(point, input.seq, writes)?;
                }
                DeltaEdit::Mark(mark) => {
                    let collection = schema
                        .bound(input.source, delta.collection)
                        .map_err(|_| Refusal::WrongCollection)?;
                    let span = SpanKeys::new(collection, &mark.span)?;
                    let hole = mark.coverage == Coverage::Hole;
                    stage
                        .ticket_edits
                        .retire(tickets, delta.collection, (!hole).then_some(&span));
                    stage.marks.stage(
                        store,
                        jobs,
                        collection,
                        span,
                        mark.coverage.clone(),
                        None,
                    )?;
                    stage.has_hole |= hole;
                }
                DeltaEdit::Replace(page) => {
                    let collection = schema
                        .bound(input.source, delta.collection)
                        .map_err(|_| Refusal::WrongCollection)?;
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
        Ok(stage)
    }

    fn point(&mut self, point: Point<'_>, stamp: u64, writes: &mut Writes) -> Result<(), Refusal> {
        point.apply(
            self.store,
            self.jobs,
            stamp,
            &mut self.rows,
            writes,
            &mut self.counts,
        )
    }

    fn replace(
        &mut self,
        collection: &Collection<'_>,
        page: &Page,
        writes: &mut Writes,
    ) -> Result<(), Refusal> {
        let ticket = &page.ticket;
        let span = SpanKeys::new(collection, &ticket.span)?;
        let mut supplied = BTreeSet::new();
        let mut points = Vec::new();
        for row in &page.rows {
            let point = Point::put(collection, row)?;
            let (_, position) = point.put.as_ref().expect("page put");
            let at = collection
                .position_key(position)
                .map_err(|_| Refusal::WrongPage)?;
            if !position.order.starts_with(&ticket.span.prefix)
                || at < span.lo
                || at >= span.hi
                || !supplied.insert(point.key.clone())
            {
                return Err(Refusal::WrongPage);
            }
            points.push(point);
        }
        self.ticket_edits
            .retire(self.tickets, collection.id, Some(&span));
        let hi = span.hi.clone();
        let prefix = span.prefix.clone();
        let mut runs = Vec::new();
        self.marks.stage(
            self.store,
            self.jobs,
            collection,
            span,
            Coverage::Loaded,
            Some(&mut runs),
        )?;
        let mut old = BTreeMap::<_, Vec<_>>::new();
        for (i, (lo, generation)) in runs.iter().enumerate() {
            let hi = runs.get(i + 1).map_or(&hi, |(cut, _)| cut);
            let prefix = order_prefix(collection.id, &prefix, *generation);
            let lower = [prefix.as_slice(), lo].concat();
            let upper = [prefix.as_slice(), hi].concat();
            let bounds = (
                Bound::Included(lower.as_slice()),
                Bound::Excluded(upper.as_slice()),
            );
            let mut record = |key: &[u8]| {
                let position = key
                    .strip_prefix(prefix.as_slice())
                    .ok_or(Refusal::DamagedStore)?;
                let key_bytes = primary_from_position(collection, position)?;
                if !supplied.contains(&key_bytes) {
                    old.entry(key_bytes).or_default().push(key.to_vec());
                }
                Ok::<_, Refusal>(())
            };
            let mut result = Ok(());
            self.store
                .range(
                    Range {
                        lo: bounds.0,
                        hi: bounds.1,
                        limit: usize::MAX,
                        reverse: false,
                    },
                    &mut |key, value| {
                        result = if value.is_empty() {
                            record(key)
                        } else {
                            Err(Refusal::DamagedStore)
                        };
                        result.is_ok()
                    },
                )
                .map_err(definite_refusal)?;
            result?;
            for key in writes
                .orders
                .as_ref()
                .expect("page order overlay")
                .range::<[u8], _>(bounds)
            {
                record(key)?;
            }
        }
        point::gather(
            self.store,
            &mut self.rows,
            points
                .iter()
                .map(|p| (p.key.as_slice(), collection))
                .chain(old.keys().map(|key| (key.as_slice(), collection))),
        )?;
        let capture = ticket.captured_seq;
        for point in points {
            let newer_live = match self.rows[&point.key].as_ref() {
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
                self.point(point, capture, writes)?;
            }
        }
        for (key, orders) in old {
            if let Some(row) = &self.rows[&key] {
                let order = order_key(collection, &row.position, row.generation)
                    .map_err(|_| Refusal::DamagedStore)?;
                if row.stamp <= capture && orders.contains(&order) {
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
        }
        Ok(())
    }
}
