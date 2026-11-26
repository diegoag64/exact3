use crate::coverage::{SpanKeys, Spans};
use exact_collection_api::{CollectionId, Refusal, Ticket};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct Tickets {
    nonce: u64,
    books: BTreeMap<CollectionId, Book>,
    #[cfg(debug_assertions)]
    pub(crate) visits: std::cell::Cell<(usize, usize)>,
}

#[derive(Default)]
struct Book {
    live: Live,
    removed: Removals,
    stamps: BTreeSet<(u64, Vec<u8>)>,
}

type Live = BTreeMap<u64, (Ticket, SpanKeys)>;
type Removals = BTreeMap<Vec<u8>, u64>;
type Stamps = BTreeMap<Vec<u8>, (u64, Option<u64>)>;

impl Book {
    fn prune(&mut self) {
        let Some(capture) = oldest(&self.live) else {
            self.removed.clear();
            self.stamps.clear();
            return;
        };
        while self
            .stamps
            .first()
            .is_some_and(|(stamp, _)| *stamp <= capture)
        {
            let (_, key) = self.stamps.pop_first().expect("old removal");
            self.removed.remove(&key);
        }
    }

    fn remove(&mut self, key: Vec<u8>, stamp: u64, original: Option<u64>) {
        if let Some(prior) = original {
            self.stamps.remove(&(prior, key.clone()));
        }
        self.removed.insert(key.clone(), stamp);
        self.stamps.insert((stamp, key));
    }
}

// One collection has one source, so captures in nonce order have nondecreasing heads.
fn oldest(live: &Live) -> Option<u64> {
    live.first_key_value()
        .map(|(_, (ticket, _))| ticket.captured_seq)
}

impl Tickets {
    pub(crate) fn capture(
        &mut self,
        mut ticket: Ticket,
        keys: SpanKeys,
    ) -> Result<Ticket, Refusal> {
        if self
            .books
            .get(&ticket.collection)
            .is_some_and(|book| book.live.len() == 64)
        {
            return Err(Refusal::TooManyTickets);
        }
        self.nonce = self.nonce.checked_add(1).ok_or(Refusal::Exhausted)?;
        ticket.nonce = self.nonce;
        self.books
            .entry(ticket.collection)
            .or_default()
            .live
            .insert(ticket.nonce, (ticket.clone(), keys));
        Ok(ticket)
    }

    pub(crate) fn cancel(&mut self, grant: u64, ticket: &Ticket) -> Result<(), Refusal> {
        let book = self
            .books
            .get_mut(&ticket.collection)
            .ok_or(Refusal::StaleTicket)?;
        if ticket.grant != grant || book.live.get(&ticket.nonce).map(|(t, _)| t) != Some(ticket) {
            return Err(Refusal::StaleTicket);
        }
        book.live.remove(&ticket.nonce);
        book.prune();
        Ok(())
    }

    pub(crate) fn end(&mut self, grant: u64) {
        self.books.retain(|_, book| {
            book.live.retain(|_, (ticket, _)| ticket.grant != grant);
            book.prune();
            !book.live.is_empty()
        });
    }

    pub(crate) fn covers(
        &self,
        id: CollectionId,
        prefix: &[u8],
        cut: &[u8],
        forward: bool,
    ) -> bool {
        self.books.get(&id).is_some_and(|book| {
            book.live
                .values()
                .any(|(_, span)| span.covers(prefix, cut, !forward))
        })
    }

    pub(crate) fn clear(&mut self) {
        self.books.clear();
    }
}

#[derive(Default)]
pub(crate) struct TicketEdits {
    retirements: BTreeMap<CollectionId, Option<Spans>>,
    removed: BTreeMap<CollectionId, Stamps>,
}

impl TicketEdits {
    pub(crate) fn validate(
        &self,
        tickets: &Tickets,
        grant: u64,
        ticket: &Ticket,
    ) -> Result<(), Refusal> {
        let live = tickets
            .books
            .get(&ticket.collection)
            .and_then(|book| book.live.get(&ticket.nonce));
        if ticket.grant != grant
            || !live.is_some_and(|(live, span)| {
                live == ticket && !self.retired(ticket.collection, span)
            })
        {
            return Err(Refusal::StaleTicket);
        }
        Ok(())
    }

    fn retired(&self, id: CollectionId, span: &SpanKeys) -> bool {
        self.retirements
            .get(&id)
            .is_some_and(|spans| spans.as_ref().is_none_or(|spans| spans.intersects(span)))
    }

    pub(crate) fn retire(&mut self, id: CollectionId, span: Option<&SpanKeys>) {
        match span {
            None => {
                self.retirements.insert(id, None);
            }
            Some(span) => {
                if let Some(spans) = self
                    .retirements
                    .entry(id)
                    .or_insert_with(|| Some(Spans::default()))
                {
                    spans.add(span);
                }
            }
        }
    }

    pub(crate) fn record(&mut self, tickets: &Tickets, id: CollectionId, key: Vec<u8>, stamp: u64) {
        if tickets
            .books
            .get(&id)
            .and_then(|book| oldest(&book.live))
            .is_none_or(|capture| stamp <= capture)
        {
            return;
        }
        let prior = self.stamp(tickets, id, &key);
        if prior.is_none_or(|(prior, _)| stamp > prior) {
            self.removed
                .entry(id)
                .or_default()
                .insert(key, (stamp, prior.and_then(|(_, original)| original)));
        }
    }

    pub(crate) fn protected(
        &self,
        tickets: &Tickets,
        id: CollectionId,
        key: &[u8],
        capture: u64,
    ) -> bool {
        self.stamp(tickets, id, key)
            .is_some_and(|(stamp, _)| stamp > capture)
    }

    fn stamp(&self, tickets: &Tickets, id: CollectionId, key: &[u8]) -> Option<(u64, Option<u64>)> {
        #[cfg(debug_assertions)]
        tickets
            .visits
            .set((tickets.visits.get().0, tickets.visits.get().1 + 1));
        self.removed
            .get(&id)
            .and_then(|map| map.get(key))
            .copied()
            .or_else(|| {
                let stamp = *tickets.books.get(&id)?.removed.get(key)?;
                Some((stamp, Some(stamp)))
            })
    }

    pub(crate) fn publish(self, tickets: &mut Tickets) {
        for (&id, spans) in &self.retirements {
            if let Some(book) = tickets.books.get_mut(&id) {
                #[cfg(debug_assertions)]
                tickets.visits.set((
                    tickets.visits.get().0 + book.live.len(),
                    tickets.visits.get().1,
                ));
                book.live.retain(|_, (_, span)| {
                    spans.as_ref().is_some_and(|spans| !spans.intersects(span))
                });
                book.prune();
            }
        }
        for (id, removes) in self.removed {
            let book = tickets.books.get_mut(&id).expect("staged remove book");
            if let Some(capture) = oldest(&book.live) {
                for (key, (stamp, original)) in removes {
                    if stamp > capture {
                        book.remove(key, stamp, original);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../tests/model/ticket_history.rs"]
mod tests;
