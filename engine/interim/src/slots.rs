use super::*;
use exact_plan::StrId;
use exact_runner::compare::same;

type SlotValue = (StrId, Value);

type SlotValues = Vec<SlotValue>;

#[derive(Default)]
pub(super) struct SlotSnapshot {
    sequence: Option<u64>,
    // Root slots in plan declaration order.
    values: SlotValues,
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
    pub(super) fn refresh_slots(&mut self, _before: bool) -> Option<SlotValues> {
        let sequence = self.runner.as_ref().map(Runner::seq);
        let current = self.slot_snapshot.sequence == sequence;
        #[cfg(any(debug_assertions, exact_slot_tests))]
        let current = current && !self.slot_work.uncached;
        #[cfg(all(test, any(debug_assertions, exact_slot_tests)))]
        let current = current
            || (self.slot_work.ignore_reset && sequence.is_none())
            || (self.slot_work.ignore_commit && !_before);
        if current {
            return None;
        }
        let values = self.runner.as_ref().map_or_else(Vec::new, |runner| {
            self.plan
                .slots
                .iter()
                .filter_map(|slot| {
                    let value = runner.slot(self.plan.str(slot.name))?;
                    #[cfg(any(debug_assertions, exact_slot_tests))]
                    if self.slot_work.uncached {
                        let encoded = json(value);
                        self.slot_work.encoded(&self.at, &encoded);
                        std::hint::black_box(encoded);
                    }
                    Some((slot.name, value.clone()))
                })
                .collect()
        });
        self.slot_snapshot.sequence = sequence;
        Some(std::mem::replace(&mut self.slot_snapshot.values, values))
    }

    pub(super) fn slot_writes(&mut self, old_values: &mut Vec<Option<String>>) -> Vec<Write> {
        let assignments = self
            .runner
            .as_mut()
            .map(|runner| runner.take_assignment_writes())
            .unwrap_or_default();
        let Some(before) = self.refresh_slots(false) else {
            return Vec::new();
        };
        Journal {
            plan: &self.plan,
            at: &mut self.at,
            map: self.map.as_deref(),
            assignments: &assignments,
            #[cfg(any(debug_assertions, exact_slot_tests))]
            work: &self.slot_work,
        }
        .writes(&before, &self.slot_snapshot.values, old_values)
    }

    pub(super) fn recheck_slots_after_write(&mut self) {
        let recheck = S::CALLS;
        #[cfg(all(test, any(debug_assertions, exact_slot_tests)))]
        let recheck = recheck && !self.slot_work.keep_after_write_hook;
        if recheck {
            // A write hook can adopt a store snapshot without advancing the
            // sequence. The values go too: a runner taken before the next turn
            // also reads as no sequence, and its successor's boot must record
            // every slot.
            self.slot_snapshot = SlotSnapshot::default();
        }
    }

    #[cfg(any(debug_assertions, exact_slot_tests))]
    #[doc(hidden)]
    pub fn take_slot_work(&self) -> [usize; 2] {
        self.slot_work.counts.take()
    }

    #[cfg(any(debug_assertions, exact_slot_tests))]
    #[doc(hidden)]
    pub fn retained_slot_storage(&self) -> [usize; 3] {
        let values = &self.slot_snapshot.values;
        let heap = values.capacity().saturating_mul(size_of::<SlotValue>());
        [values.len(), 0, heap]
    }

    #[cfg(any(debug_assertions, exact_slot_tests))]
    #[doc(hidden)]
    pub fn seed_uncached_slots(&mut self) {
        self.slot_work.uncached = true;
    }
}

struct Journal<'a> {
    plan: &'a Plan,
    at: &'a mut Ledger,
    map: Option<&'a build::Sites>,
    assignments: &'a [(u64, u32, Value)],
    #[cfg(any(debug_assertions, exact_slot_tests))]
    work: &'a Work,
}

impl Journal<'_> {
    #[inline(never)]
    fn writes(
        &mut self,
        before: &[SlotValue],
        after: &[SlotValue],
        old_values: &mut Vec<Option<String>>,
    ) -> Vec<Write> {
        let mapped = self.map.is_some();
        let mut writes = Vec::new();
        for (index, (name, current)) in after.iter().enumerate() {
            let prior = before.get(index).map(|(_, value)| value);
            if prior.is_some_and(|old| same(old, current)) {
                continue;
            }
            let value = self.encode(current);
            let old = prior
                .filter(|old| mapped || !certainly_different(old, current))
                .map(|old| self.encode(old));
            if old.as_ref() == Some(&value) {
                continue;
            }
            let slot = self.plan.str(*name);
            if mapped {
                old_values.push(old);
            }
            // The runner observes assignments in development builds.
            let source = if cfg!(debug_assertions) && mapped {
                self.assignments
                    .iter()
                    .rev()
                    .find(|(_, s, assigned)| {
                        self.plan.str(self.plan.slots[*s as usize].name) == slot
                            && (same(assigned, current)
                                || (prior.is_none_or(|old| !same(assigned, old))
                                    && self.encode(assigned) == value))
                    })
                    .and_then(|(pc, _, _)| self.map?(build::At::Write(*pc), &mut self.at.files))
            } else {
                None
            };
            writes.push(Write {
                source,
                slot: slot.into(),
                value,
            });
        }
        writes
    }

    fn encode(&self, value: &Value) -> String {
        let encoded = json(value);
        #[cfg(any(debug_assertions, exact_slot_tests))]
        self.work.encoded(self.at, &encoded);
        encoded
    }
}

#[cfg(any(debug_assertions, exact_slot_tests))]
impl Work {
    fn encoded(&self, _at: &Ledger, value: &str) {
        #[cfg(debug_assertions)]
        if _at.scroll_work.get()[3] != usize::MAX {
            layout::count(&_at.scroll_work, 3);
        }
        let [encodings, bytes] = self.counts.get();
        self.counts.set([
            encodings.saturating_add(1),
            bytes.saturating_add(value.len()),
        ]);
    }
}

// The untyped encoder writes every field in order, escapes text losslessly,
// and gives finite numbers round-tripping text. Some different kinds share JSON.
#[inline(never)]
pub(super) fn certainly_different(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::List(left), Value::List(right)) | (Value::Record(left), Value::Record(right)) => {
            left.len() != right.len()
                || (!same(a, b)
                    && left
                        .iter()
                        .zip(right.iter())
                        .any(|(a, b)| certainly_different(a, b)))
        }
        // The encoder writes a present option as its content.
        (Value::Option(Some(a)), Value::Option(Some(b))) => certainly_different(a, b),
        (Value::Number(a), Value::Number(b)) => a.is_finite() && b.is_finite() && a != b,
        (Value::Bool(a), Value::Bool(b)) => a != b,
        (exact_plan::str_value!(), exact_plan::str_value!()) => a != b,
        _ => false,
    }
}
