use super::{Shared, Window, WindowEnd, WindowId};
use crate::RawViewFacts;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub(super) struct Offer<W> {
    owner: Mutex<Option<W>>,
}

impl<W> Offer<W> {
    pub(super) fn new(owner: W) -> Arc<Self> {
        Arc::new(Self {
            owner: Mutex::new(Some(owner)),
        })
    }
}

struct Entry<W> {
    id: WindowId,
    opened_at_ns: u64,
    offer: Arc<Offer<W>>,
}

impl<W: Send + 'static> Entry<W> {
    fn take(&self) -> W {
        self.offer.owner.lock().unwrap().take().unwrap()
    }
}

struct Retired<W> {
    entry: Arc<Entry<W>>,
    previous: Option<Arc<Retired<W>>>,
}

#[derive(Clone)]
struct End {
    id: WindowId,
    // The outer option distinguishes a crossing abort from a live window.
    requested: Option<Option<u64>>,
}

// Count frame-owned, pending, staged and retired windows until owner release.
const WINDOW_CAPACITY: usize = 4;

pub(super) struct Windows<W> {
    sequence: u64,
    latest: u64,
    ends: Arc<BTreeMap<u64, End>>,
    pending: Option<Arc<Entry<W>>>,
    staged: Option<Arc<Entry<W>>>,
    retired: Option<Arc<Retired<W>>>,
    facts: Option<(RawViewFacts, bool)>,
    pub(super) density: Option<f32>,
}

impl<W> Clone for Windows<W> {
    fn clone(&self) -> Self {
        Self {
            sequence: self.sequence,
            latest: self.latest,
            ends: self.ends.clone(),
            pending: self.pending.clone(),
            staged: self.staged.clone(),
            retired: self.retired.clone(),
            facts: self.facts,
            density: self.density,
        }
    }
}

impl<W> Default for Windows<W> {
    fn default() -> Self {
        Self {
            sequence: 0,
            latest: 0,
            ends: Arc::default(),
            pending: None,
            staged: None,
            retired: None,
            facts: None,
            density: None,
        }
    }
}

pub(super) struct Handoff<W> {
    pending: Option<Arc<Entry<W>>>,
    retired: Option<Arc<Retired<W>>>,
    pub(super) facts: Option<(WindowId, RawViewFacts)>,
}

impl<W: Send + 'static> Handoff<W> {
    pub(super) fn take(self, shared: &Arc<Shared<W>>) -> Option<Window<W>> {
        let mut releases = Vec::new();
        let mut retired = self.retired.as_deref();
        while let Some(node) = retired {
            releases.push(&node.entry);
            retired = node.previous.as_deref();
        }
        for entry in releases.iter().rev() {
            drop(entry.take());
            entry.id.end.complete();
        }
        if !releases.is_empty() {
            shared.update(|state| {
                for entry in &releases {
                    state.windows.complete(&entry.id);
                }
            });
        }
        self.pending.map(|entry| Window {
            id: entry.id.clone(),
            opened_at_ns: entry.opened_at_ns,
            owner: Some(entry.take()),
            shared: shared.clone(),
        })
    }
}

impl<W: Send + 'static> Windows<W> {
    pub(super) fn requested(&self, id: &WindowId) -> Option<Option<u64>> {
        self.ends.get(&id.sequence).and_then(|end| end.requested)
    }

    fn ended(&self, id: &WindowId) -> bool {
        self.requested(id).is_some() || id.end.requested.load().is_some()
    }

    fn end(&mut self, sequence: u64, stamp: Option<u64>) {
        if let Some(end) = Arc::make_mut(&mut self.ends).get_mut(&sequence) {
            if end.requested.is_none() {
                end.requested = Some(end.id.end.requested.load().as_deref().copied().or(stamp));
            }
        }
    }

    pub(super) fn end_all(&mut self, stamp: Option<u64>) {
        self.end(self.latest, stamp);
        if let Some(staged) = &self.staged {
            self.end(staged.id.sequence, stamp);
        }
        self.facts = None;
    }

    pub(super) fn complete(&mut self, id: &WindowId) {
        Arc::make_mut(&mut self.ends).remove(&id.sequence);
        if id.sequence == self.latest {
            self.facts = None;
        }
    }

    pub(super) fn full(&mut self) -> bool {
        if self.ends.len() < WINDOW_CAPACITY {
            return false;
        }
        // A holder can return between owner completion and the frame's
        // bookkeeping exchange. Reclaim those completed slots before refusing.
        let ends = Arc::make_mut(&mut self.ends);
        ends.retain(|_, end| !end.id.end.completed());
        if !ends.contains_key(&self.latest) {
            self.facts = None;
        }
        ends.len() >= WINDOW_CAPACITY
    }

    fn entry(
        &mut self,
        identity: &Arc<()>,
        offer: &Arc<Offer<W>>,
        at_ns: u64,
    ) -> Option<Arc<Entry<W>>> {
        self.sequence = self.sequence.checked_add(1)?;
        let id = WindowId {
            crossing: identity.clone(),
            sequence: self.sequence,
            end: Arc::new(WindowEnd::default()),
        };
        Arc::make_mut(&mut self.ends).insert(
            self.sequence,
            End {
                id: id.clone(),
                requested: None,
            },
        );
        Some(Arc::new(Entry {
            id,
            opened_at_ns: at_ns,
            offer: offer.clone(),
        }))
    }

    fn retire(&mut self, entry: Arc<Entry<W>>) {
        self.retired = Some(Arc::new(Retired {
            entry,
            previous: self.retired.take(),
        }));
    }

    fn publish(&mut self, entry: Arc<Entry<W>>, facts: RawViewFacts, at_ns: u64) {
        if self.pending.is_none() {
            self.end(self.latest, Some(at_ns));
        }
        self.latest = entry.id.sequence;
        self.facts = Some((facts, true));
        self.density = Some(facts.density);
        if let Some(old) = self.pending.replace(entry) {
            self.retire(old);
        }
    }

    pub(super) fn open(
        &mut self,
        identity: &Arc<()>,
        offer: &Arc<Offer<W>>,
        at_ns: u64,
        facts: RawViewFacts,
    ) -> Option<WindowId> {
        let entry = self.entry(identity, offer, at_ns)?;
        let id = entry.id.clone();
        self.publish(entry, facts, at_ns);
        Some(id)
    }

    pub(super) fn stage(
        &mut self,
        identity: &Arc<()>,
        offer: &Arc<Offer<W>>,
        at_ns: u64,
    ) -> (Option<WindowId>, bool) {
        let Some(entry) = self.entry(identity, offer, at_ns) else {
            return (None, false);
        };
        let id = entry.id.clone();
        if let Some(old) = self.staged.replace(entry) {
            self.retire(old);
            return (Some(id), true);
        }
        (Some(id), false)
    }

    pub(super) fn publish_staged(
        &mut self,
        id: &WindowId,
        facts: RawViewFacts,
        at_ns: u64,
    ) -> bool {
        if self
            .staged
            .as_ref()
            .is_none_or(|entry| &entry.id != id || self.ended(id))
        {
            return false;
        }
        let entry = self.staged.take().unwrap();
        self.publish(entry, facts, at_ns);
        true
    }

    pub(super) fn update(&mut self, id: &WindowId, facts: RawViewFacts) -> (bool, bool) {
        if self.latest != id.sequence
            || !self.ends.contains_key(&self.latest)
            || self.ended(id)
            || id.completed()
        {
            return (false, false);
        }
        if self.facts.is_some_and(|(last, _)| last == facts) {
            return (true, false);
        }
        self.facts = Some((facts, true));
        self.density = Some(facts.density);
        (true, true)
    }

    pub(super) fn invalidate(&mut self, id: &WindowId) -> bool {
        self.latest == id.sequence && self.facts.take().is_some()
    }

    pub(super) fn has_work(&self) -> bool {
        self.ends
            .values()
            .any(|end| end.requested.is_some() || end.id.end.requested.load().is_some())
    }

    pub(super) fn can_drain(&self) -> bool {
        self.needs_release() || self.facts.is_some_and(|(_, pending)| pending)
    }

    pub(super) fn needs_release(&self) -> bool {
        self.retired.is_some()
            || self
                .pending
                .as_ref()
                .is_some_and(|entry| self.ended(&entry.id))
            || self
                .staged
                .as_ref()
                .is_some_and(|entry| self.ended(&entry.id))
    }

    pub(super) fn take_ended(&mut self) -> Handoff<W> {
        if self
            .ends
            .get(&self.latest)
            .is_some_and(|end| self.ended(&end.id))
        {
            self.facts = None;
            if let Some(entry) = self.pending.take() {
                self.retire(entry);
            }
        }
        if self
            .staged
            .as_ref()
            .is_some_and(|entry| self.ended(&entry.id))
        {
            let entry = self.staged.take().unwrap();
            self.retire(entry);
        }
        Handoff {
            pending: None,
            retired: self.retired.take(),
            facts: None,
        }
    }

    pub(super) fn drain(&mut self) -> Handoff<W> {
        let mut handoff = self.take_ended();
        let facts = self.facts.as_mut().and_then(|(raw, pending)| {
            std::mem::take(pending).then(|| (self.ends[&self.latest].id.clone(), *raw))
        });
        handoff.pending = facts.is_some().then(|| self.pending.take()).flatten();
        handoff.facts = facts;
        handoff
    }

    #[cfg(test)]
    pub(super) fn retired_count(&self) -> usize {
        std::iter::successors(self.retired.as_deref(), |node| node.previous.as_deref()).count()
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.ends.is_empty() && self.pending.is_none()
    }
}
