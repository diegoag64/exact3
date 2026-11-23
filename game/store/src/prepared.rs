//! An index prepared apart from its committed reader; commit only swaps storage.
use exact_game_data::OrderedMap;

/// Edits a spare index and publishes it without allocation or comparison. An
/// abandoned edit is rebuilt from the committed index at the next edit.
pub struct PreparedMap<K, V> {
    current: OrderedMap<K, V>,
    next: OrderedMap<K, V>,
    changes: Vec<(K, Option<V>)>,
    epoch: u64,
    editing: bool,
    rebuild: bool,
    peak: usize,
}
impl<K: Ord, V> Default for PreparedMap<K, V> {
    fn default() -> Self {
        Self {
            current: OrderedMap::new(),
            next: OrderedMap::new(),
            changes: Vec::new(),
            epoch: 0,
            editing: false,
            rebuild: false,
            peak: 0,
        }
    }
}
impl<K: Ord, V> std::ops::Deref for PreparedMap<K, V> {
    type Target = OrderedMap<K, V>;
    fn deref(&self) -> &Self::Target {
        &self.current
    }
}
fn copied<K: Ord + Clone, V: Clone>(map: &OrderedMap<K, V>) -> OrderedMap<K, V> {
    let mut out = OrderedMap::new();
    for (key, value) in map.iter() {
        out.insert(key.clone(), value.clone());
    }
    out
}
impl<K: Ord + Clone, V: Clone> Clone for PreparedMap<K, V> {
    fn clone(&self) -> Self {
        Self {
            current: copied(&self.current),
            next: copied(&self.current),
            peak: self.peak,
            ..Self::default()
        }
    }
}
impl<K: Ord + Clone, V: Clone> PreparedMap<K, V> {
    fn prepare(&mut self, epoch: u64) {
        if self.editing && self.epoch == epoch {
            return;
        }
        if self.editing || self.rebuild {
            self.next = copied(&self.current);
            self.rebuild = false;
        } else {
            for (key, value) in &self.changes {
                match value {
                    Some(value) => {
                        self.next.insert(key.clone(), value.clone());
                    }
                    None => {
                        self.next.remove(key);
                    }
                }
            }
        }
        self.changes.clear();
        self.editing = true;
        self.epoch = epoch;
    }
    /// The result of edits in this epoch, or the committed value before editing.
    pub fn planned(&self, epoch: u64, key: &K) -> Option<&V> {
        if self.editing && self.epoch == epoch {
            self.next.get(key)
        } else {
            self.current.get(key)
        }
    }
    pub fn insert(&mut self, epoch: u64, key: K, value: V) {
        self.prepare(epoch);
        self.changes.push((key.clone(), Some(value.clone())));
        self.next.insert(key, value);
        self.peak = self.peak.max(self.next.len());
    }
    pub fn remove(&mut self, epoch: u64, key: &K) -> Option<V> {
        self.prepare(epoch);
        self.changes.push((key.clone(), None));
        self.next.remove(key)
    }
    pub fn planned_len(&self, epoch: u64) -> usize {
        if self.editing && self.epoch == epoch {
            self.next.len()
        } else {
            self.current.len()
        }
    }
    pub fn commit(&mut self, epoch: u64) {
        if self.editing && self.epoch == epoch {
            std::mem::swap(&mut self.current, &mut self.next);
            self.editing = false;
        }
    }
    pub fn contract(&mut self, epoch: u64, retain: bool) {
        let held = self.planned_len(epoch);
        self.peak = self.peak.max(held);
        if !retain && self.peak > 4 * held {
            self.compact(epoch);
            self.peak = held;
        }
    }
    pub fn retire(&mut self) {
        if self.rebuild && !self.editing {
            self.next = OrderedMap::new();
            self.changes.clear();
            self.changes.shrink_to_fit();
        }
    }
    pub fn peak(&self) -> usize {
        self.peak
    }
    /// Reclaims index storage during preparation after a contraction.
    pub fn compact(&mut self, epoch: u64) {
        self.prepare(epoch);
        self.next = copied(&self.next);
        self.rebuild = true;
        self.changes.shrink_to_fit();
    }
    #[cfg(debug_assertions)]
    pub fn set_fault(&mut self, fault: exact_game_data::IndexFault) {
        self.current.set_fault(fault);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contraction_retires_the_spare_index_without_another_edit() {
        let mut map = PreparedMap::default();
        for key in 0..64 {
            map.insert(1, key, key);
        }
        map.contract(1, false);
        map.commit(1);
        for key in 8..64 {
            map.remove(2, &key);
        }
        map.contract(2, false);
        map.commit(2);
        map.retire();
        assert!(
            map.next.len() <= 4 * map.current.len()
                && map.changes.capacity() <= 4 * map.current.len()
        );
    }
    #[test]
    fn an_abandoned_batch_keeps_the_reader_and_the_next_edit_starts_over() {
        let mut map = PreparedMap::default();
        map.insert(1, 1, 10);
        map.insert(1, 2, 20);
        map.commit(1);
        map.remove(2, &1);
        map.insert(2, 2, 21);
        assert_eq!(map.get(&1), Some(&10));
        assert_eq!(map.get(&2), Some(&20));
        map.insert(3, 3, 30);
        map.commit(3);
        assert_eq!(map.get(&1), Some(&10));
        assert_eq!(map.get(&2), Some(&20));
        map.remove(4, &1);
        map.commit(4);
        assert_eq!(map.get(&1), None);
        assert_eq!(map.get(&3), Some(&30));
    }
}
