use super::*;

#[derive(Default)]
pub(super) struct EncodedSlots {
    sequence: Option<u64>,
    values: Vec<(String, String)>,
}

impl EncodedSlots {
    pub(super) fn changed<'a>(
        &'a self,
        previous: Option<&'a [(String, String)]>,
    ) -> (&'a [(String, String)], &'a [(String, String)]) {
        match previous {
            Some(before) => (before, &self.values),
            None => (&self.values, &[]),
        }
    }
}

#[cfg(any(debug_assertions, exact_slot_tests))]
#[derive(Default)]
pub(super) struct Work {
    pub counts: std::cell::Cell<[usize; 2]>,
    pub uncached: bool,
    #[cfg(test)]
    pub ignore_reset: bool,
    #[cfg(test)]
    pub ignore_commit: bool,
    #[cfg(test)]
    pub keep_after_write_hook: bool,
}

impl<S: Answering> Interim<S> {
    #[inline(never)]
    pub(super) fn refresh_slots(&mut self, _before: bool) -> Option<Vec<(String, String)>> {
        // Each snapshot uses the turn's value encoder. Capture masks the written
        // record at its boundary, independently of the slot snapshots.
        let sequence = self.runner.as_ref().map(Runner::seq);
        let current = self.encoded_slots.sequence == sequence;
        #[cfg(any(debug_assertions, exact_slot_tests))]
        let current = current && !self.slot_work.uncached;
        #[cfg(all(test, any(debug_assertions, exact_slot_tests)))]
        let current = current
            || (self.slot_work.ignore_reset && sequence.is_none())
            || (self.slot_work.ignore_commit && !_before);
        if current {
            return None;
        }
        let values = self.slots();
        self.encoded_slots.sequence = sequence;
        Some(std::mem::replace(&mut self.encoded_slots.values, values))
    }

    pub(super) fn forget_slots_after_write(&mut self) {
        let forget = S::CALLS;
        #[cfg(all(test, any(debug_assertions, exact_slot_tests)))]
        let forget = forget && !self.slot_work.keep_after_write_hook;
        if forget {
            // A write hook can adopt a store snapshot without advancing the sequence.
            self.encoded_slots = EncodedSlots::default();
        }
    }

    #[cfg(any(debug_assertions, exact_slot_tests))]
    pub(super) fn counted_slot_value(&self, value: &Value) -> String {
        let value = json(value);
        #[cfg(debug_assertions)]
        if self.at.scroll_work.get()[3] != usize::MAX {
            self.count_scroll_work(3);
        }
        let [encodings, bytes] = self.slot_work.counts.get();
        self.slot_work.counts.set([
            encodings.saturating_add(1),
            bytes.saturating_add(value.len()),
        ]);
        value
    }

    #[cfg(any(debug_assertions, exact_slot_tests))]
    #[doc(hidden)]
    pub fn take_slot_work(&self) -> [usize; 2] {
        self.slot_work.counts.take()
    }

    #[cfg(any(debug_assertions, exact_slot_tests))]
    #[doc(hidden)]
    pub fn retained_slot_storage(&self) -> [usize; 3] {
        let values = &self.encoded_slots.values;
        let mut json = 0usize;
        let mut heap = values
            .capacity()
            .saturating_mul(size_of::<(String, String)>());
        for (name, value) in values {
            json = json.saturating_add(value.len());
            heap = heap
                .saturating_add(name.capacity())
                .saturating_add(value.capacity());
        }
        [values.len(), json, heap]
    }

    #[cfg(any(debug_assertions, exact_slot_tests))]
    #[doc(hidden)]
    pub fn seed_uncached_slots(&mut self) {
        self.slot_work.uncached = true;
    }
}
