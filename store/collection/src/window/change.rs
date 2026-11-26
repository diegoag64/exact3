use super::{Lease, View, Window};
use crate::{
    storage::{family_key, primary_key, PrimaryRecord},
    tickets::Tickets,
    Engine, ViewNotice, ViewObserver,
};
use exact_collection_api::*;
use exact_store_api::Store;
use std::sync::Arc;

impl Window {
    pub(crate) fn end(&mut self, grant: Option<u64>) {
        if grant.is_none_or(|grant| grant == self.grant) {
            self.lease = None;
        }
    }
}

impl<S: Store> Engine<'_, S> {
    pub(crate) fn view_notice(&mut self, input: ViewNotice<'_>) {
        if let Some(lease) = self.window.lease.as_mut() {
            lease.notice(self.schema, self.tickets.get_mut(), input);
        }
    }
}

impl ViewObserver for Lease {
    fn notice(&mut self, schema: &Descriptor<'_>, tickets: &Tickets, input: ViewNotice<'_>) {
        let lease = self;
        let id = lease.selection.0;
        let collection = schema
            .collection(id)
            .unwrap_or_else(|_| crate::invariant("open collection"));
        if lease.demand.collection != id
            || collection.prefix_key(&lease.demand.prefix).ok().as_ref() != Some(&lease.selection.1)
        {
            return;
        }
        let (commit, mark) = match input {
            ViewNotice::Tickets => return update_tickets(lease, collection, tickets),
            ViewNotice::Mark(collection, span) if collection == id => (None, Some(span)),
            ViewNotice::Commit(input, batch, seq) if schema.bound(input.source, id).is_ok() => {
                lease.head = Some(seq);
                (Some((input, batch)), None)
            }
            _ => return,
        };
        let deltas = commit.into_iter().flat_map(|(input, _)| &input.deltas);
        let updates = deltas.filter_map(|delta| match &delta.edit {
            DeltaEdit::Mark(mark) if delta.collection == id => Some(&mark.span),
            DeltaEdit::Replace(page) if delta.collection == id => Some(&page.ticket.span),
            _ => None,
        });
        let mut spans = mark.into_iter().chain(updates).peekable();
        if spans.peek().is_some() {
            update_tickets(lease, collection, tickets);
        }
        let cut = |cut| collection.cut_key(&lease.demand.prefix, cut);
        let (Ok(low), Ok(high)) = (cut(&lease.view.low.cut), cut(&lease.view.high.cut)) else {
            return;
        };
        if spans.filter(|span| span.prefix == lease.demand.prefix).any(
        |span| matches!((cut(&span.lo), cut(&span.hi)), (Ok(a), Ok(b)) if a <= high && low <= b),
    ) {
        lease.coverage = true;
        lease.refresh = true;
    }
        let Some((_, batch)) = commit else { return };
        let order = [family_key(id, 2, true), lease.selection.1.clone()].concat();
        let tracked = match &lease.demand.anchor {
            Anchor::At(at) => primary_key(collection, &at.identity.key).ok(),
            _ => None,
        };
        for (key, value) in batch.entries() {
            if lease.view.keys.contains(key) {
                lease.dirty.add(key.to_vec());
                lease.refresh = true;
            }
            if let Anchor::At(at) = &mut lease.demand.anchor {
                if tracked.as_deref() == Some(key) {
                    lease.refresh = true;
                    if let Some(record) = value.and_then(|bytes| PrimaryRecord::decode(bytes).ok())
                    {
                        if record.position.order.starts_with(&lease.demand.prefix) {
                            at.position = record.position;
                        }
                    }
                }
            }
            lease.refresh |= key
                .strip_prefix(order.as_slice())
                .and_then(|key| key.get(8..))
                .is_some_and(|pos| low.as_slice() <= pos && pos <= high.as_slice());
        }
    }
}

fn update_tickets(lease: &mut Lease, collection: &Collection<'_>, tickets: &Tickets) {
    for (edge, forward) in [(&lease.view.low, false), (&lease.view.high, true)] {
        if !matches!(edge.state, EdgeState::Loading | EdgeState::Hole) {
            continue;
        }
        let Ok(cut) = collection.cut_key(&lease.demand.prefix, &edge.cut) else {
            continue;
        };
        if tickets.covers(collection.id, &lease.selection.1, &cut, forward)
            != (edge.state == EdgeState::Loading)
        {
            lease.refresh = true;
        }
    }
}

pub(super) fn diff(old: &View, next: &View) -> Edits {
    let mut working: Vec<_> = old.rows.iter().collect();
    let mut edits = Vec::new();
    for i in (0..working.len()).rev() {
        if !next.keys.contains(&working[i].1.key) {
            let (_, row) = working.remove(i);
            edits.push(Edit::Delete(Delete {
                index: i as u32,
                identity: row.value.at.identity.clone(),
            }));
        }
    }
    for (pos, row) in next.rows.iter() {
        if let Some(i) = working.iter().position(|(_, old)| old.key == row.key) {
            if working[i].1.value.at != row.value.at {
                let (_, old) = working.remove(i);
                let to = working.partition_point(|(other, _)| other < &pos);
                working.insert(to, (pos, old));
                edits.push(Edit::Move(Move {
                    from: i as u32,
                    to: to as u32,
                    at: row.value.at.clone(),
                }));
            }
        } else {
            let index = working.partition_point(|(other, _)| other < &pos);
            working.insert(index, (pos, row));
            edits.push(Edit::Insert(Insert {
                index: index as u32,
                row: row.value.clone(),
            }));
        }
    }
    for (index, ((_, old), row)) in working.into_iter().zip(next.rows.values()).enumerate() {
        if !Arc::ptr_eq(old, row) && old.value.row != row.value.row {
            edits.push(Edit::Update(Update {
                index: index as u32,
                row: row.value.clone(),
            }));
        }
    }
    edits
}
