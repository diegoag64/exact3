//! Ordered rows with stable slots until removal, for checked batch publication.
use crate::PreparedMap;
use exact_game_data::{Data, Writer};

/// The key of a look instance: any `Data + Eq` value, or a `str`.
pub trait Key {
    #[doc(hidden)]
    fn write(&self, w: &mut Writer);
}

impl<T: Data + Eq> Key for T {
    fn write(&self, w: &mut Writer) {
        self.encode(w);
    }
}

impl Key for str {
    fn write(&self, w: &mut Writer) {
        w.str(self);
    }
}

/// A located slot survives insertions and changes to other rows. Removal ends
/// its lifetime; callers finish a batch of slot writes before removing rows.
pub struct Indexed<K, V> {
    index: PreparedMap<K, usize>,
    epoch: u64,
    added: usize,
    removed: usize,
    #[cfg(debug_assertions)]
    searches: std::cell::Cell<u64>,
    values: Vec<Option<V>>,
    free: Vec<usize>,
}
impl<K: Ord + Clone, V> Default for Indexed<K, V> {
    fn default() -> Self {
        Self::new()
    }
}
impl<K: Ord + Clone, V> Indexed<K, V> {
    pub fn new() -> Self {
        Self {
            index: PreparedMap::default(),
            epoch: 0,
            added: 0,
            removed: 0,
            #[cfg(debug_assertions)]
            searches: Default::default(),
            values: Vec::new(),
            free: Vec::new(),
        }
    }
    pub fn locate(&self, key: &K) -> Option<usize> {
        #[cfg(debug_assertions)]
        let before = self.index.comparisons();
        let found = self.index.get(key).copied();
        #[cfg(debug_assertions)]
        self.searches.set(
            self.searches
                .get()
                .saturating_add(self.index.comparisons() - before),
        );
        found
    }
    pub fn searches(&self) -> u64 {
        #[cfg(debug_assertions)]
        return self.searches.get();
        #[cfg(not(debug_assertions))]
        0
    }
    /// Probes a retained slot; removal leaves it empty until reuse.
    pub fn probe(&self, slot: usize) -> Option<&V> {
        #[cfg(debug_assertions)]
        self.searches.set(self.searches.get().saturating_add(1));
        self.values.get(slot)?.as_ref()
    }
    pub fn at(&self, slot: usize) -> &V {
        self.values[slot].as_ref().expect("a live indexed slot")
    }
    pub fn at_mut(&mut self, slot: usize) -> &mut V {
        self.values[slot].as_mut().expect("a live indexed slot")
    }
    pub fn get(&self, key: &K) -> Option<&V> {
        self.locate(key).map(|slot| self.at(slot))
    }
    pub fn prepare(&mut self) {
        self.epoch += 1;
        self.added = 0;
        self.removed = 0;
    }
    pub fn prepare_insert(&mut self, key: K) -> usize {
        let slot = if self.added < self.free.len() {
            self.free[self.free.len() - self.added - 1]
        } else {
            self.values.len() + self.added - self.free.len()
        };
        self.added += 1;
        self.values
            .reserve(self.added.saturating_sub(self.free.len()));
        self.index.insert(self.epoch, key, slot);
        slot
    }
    pub fn prepare_remove(&mut self, key: &K) -> Option<usize> {
        self.removed += 1;
        self.free.reserve(self.removed);
        let slot = self.index.remove(self.epoch, key);
        self.index.contract(self.epoch, false);
        slot
    }
    pub fn publish_insert(&mut self, slot: usize, value: V) {
        if slot == self.values.len() {
            self.values.push(Some(value));
        } else {
            self.free.pop();
            self.values[slot] = Some(value);
        }
    }
    pub fn publish_remove(&mut self, slot: usize) -> V {
        self.free.push(slot);
        self.values[slot]
            .take()
            .expect("a prepared removal is live")
    }
    /// Brings the spare index level with the published one ([`PreparedMap::settle`]).
    pub fn settle(&mut self) {
        self.index.settle();
    }
    pub fn take_replayed(&mut self) -> u64 {
        self.index.take_replayed()
    }
    pub fn publish(&mut self) {
        self.index.commit(self.epoch);
    }
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.index.iter().map(|(key, slot)| (key, self.at(*slot)))
    }
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.index.keys()
    }
    pub fn len(&self) -> usize {
        self.index.len()
    }
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }
    pub fn clear(&mut self) {
        *self = Self::new();
    }
}
impl<K: Ord + Clone, V: Clone> Clone for Indexed<K, V> {
    fn clone(&self) -> Self {
        Self {
            index: self.index.clone(),
            epoch: self.epoch,
            added: self.added,
            removed: self.removed,
            values: self.values.clone(),
            free: self.free.clone(),
            #[cfg(debug_assertions)]
            searches: self.searches.clone(),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    impl<K: Ord + Clone, V> Indexed<K, V> {
        pub fn insert(&mut self, key: K, value: V) {
            if let Some(slot) = self.locate(&key) {
                self.values[slot] = Some(value);
                return;
            }
            self.prepare();
            let slot = self.prepare_insert(key);
            self.publish_insert(slot, value);
            self.publish();
        }
        pub fn remove(&mut self, key: &K) -> Option<V> {
            self.prepare();
            let slot = self.prepare_remove(key)?;
            let value = self.publish_remove(slot);
            self.publish();
            Some(value)
        }
    }

    #[test]
    fn located_rows_survive_growth_and_neighbor_removal() {
        let mut rows = Indexed::new();
        rows.insert(4, 40);
        let slot = rows.locate(&4).unwrap();
        for key in 5..1000 {
            rows.insert(key, key * 10);
        }
        rows.remove(&5);
        *rows.at_mut(slot) = 41;
        assert_eq!(rows.get(&4), Some(&41));
        assert_eq!(rows.keys().next(), Some(&4));
    }
}
