//! Scope selection from the applied entry records.

use crate::Key;
use exact_scene::{Entry, Revision, Table};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Binding {
    pub(crate) node: u32,
    pub(crate) key: Option<Key>,
    order: u32,
    selected: bool,
    presented: bool,
}

#[derive(Default)]
pub(crate) struct Entries {
    visits: BTreeMap<u64, Binding>,
    order: BTreeSet<(u32, u64)>,
    selected: BTreeSet<(u32, u64)>,
    roots: BTreeMap<Key, usize>,
}

type Edits = BTreeMap<u64, Option<Binding>>;

impl Binding {
    fn new(entry: &Entry, key: Option<Key>) -> Self {
        #[cfg(exact_native)]
        let selected = entry.stack().is_some();
        #[cfg(not(exact_native))]
        let selected = false;
        Self {
            node: entry.node,
            key,
            order: entry.stack_order(),
            selected,
            presented: entry.node != 0 || entry.outlet != 0,
        }
    }
}

impl Entries {
    pub(crate) fn scope(&self) -> Option<Option<Key>> {
        let &(_, visit) = self.selected.last().or_else(|| self.order.last())?;
        Some(self.visits[&visit].key)
    }

    pub(crate) fn has(&self, key: Key) -> bool {
        self.roots.contains_key(&key)
    }

    pub(crate) fn prepare(
        &self,
        revision: &Revision,
        gone: &BTreeSet<Key>,
        key: impl Fn(u32) -> Option<Key>,
    ) -> (Edits, BTreeSet<Key>) {
        let whole = revision.header.whole != 0;
        let mut changes = Edits::new();
        if !whole {
            for row in revision.removals.iter().filter(|row| row.table == Table::Entry as u32) {
                changes.insert(row.key, None);
            }
        }
        for entry in &revision.entries {
            let held = (!whole).then(|| self.visits.get(&entry.visit)).flatten();
            let bound = (entry.node != 0)
                .then(|| {
                    held.filter(|prior| prior.node == entry.node)
                        .and_then(|prior| prior.key)
                        .filter(|key| !gone.contains(key))
                        .or_else(|| key(entry.node))
                })
                .flatten();
            let next = Binding::new(entry, bound);
            if whole || self.visits.get(&entry.visit) != Some(&next) {
                changes.insert(entry.visit, Some(next));
            }
        }
        if !whole && gone.iter().any(|&key| self.has(key)) {
            for (&visit, prior) in &self.visits {
                if prior.key.is_some_and(|key| gone.contains(&key)) && !changes.contains_key(&visit)
                {
                    changes.insert(visit, Some(Binding { key: key(prior.node), ..*prior }));
                }
            }
        }

        let mut counts = BTreeMap::<Key, i64>::new();
        for (&visit, binding) in &changes {
            if let Some(key) =
                (!whole).then(|| self.visits.get(&visit)).flatten().and_then(|prior| prior.key)
            {
                *counts.entry(key).or_default() -= 1;
            }
            if let Some(key) = binding.and_then(|binding| binding.key) {
                *counts.entry(key).or_default() += 1;
            }
        }
        let branches = counts
            .into_iter()
            .filter_map(|(key, diff)| {
                let old = self.roots.get(&key).copied().unwrap_or(0) as i64;
                ((old != 0) != (old + diff > 0)).then_some(key)
            })
            .collect();
        (changes, branches)
    }

    pub(crate) fn apply(&mut self, changes: Edits) {
        for (visit, next) in changes {
            if let Some(prior) = self.visits.remove(&visit) {
                let order = (prior.order, visit);
                self.order.remove(&order);
                if prior.selected {
                    self.selected.remove(&order);
                }
                if let Some(key) = prior.key {
                    let count = self.roots.get_mut(&key).expect("entry has a scope index");
                    *count -= 1;
                    if *count == 0 {
                        self.roots.remove(&key);
                    }
                }
            }
            if let Some(next) = next {
                let order = (next.order, visit);
                if next.presented {
                    self.order.insert(order);
                }
                if next.selected {
                    self.selected.insert(order);
                }
                if let Some(key) = next.key {
                    *self.roots.entry(key).or_default() += 1;
                }
                self.visits.insert(visit, next);
            }
        }
    }
}
