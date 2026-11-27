use super::*;
use core_builtin::range;
use exact_js_builtins_core::Operation as Op;
use heap::type_error;
use seam::Key;

struct SetRecord {
    object: V,
    size: f64,
    has: V,
    keys: V,
}

impl Realm {
    fn set_record(&mut self, object: V, host: &mut dyn Host) -> Run<SetRecord> {
        if !object.is_object() {
            return Err(type_error());
        }
        let size = self.get_value(object, Key::Name(b"size"), host)?;
        let size = self.to_number(size, host)?.trunc();
        if size.is_nan() {
            return Err(type_error());
        }
        if size < 0. {
            return Err(range());
        }
        let has = self.get_value(object, Key::Name(b"has"), host)?;
        if !self.is_callable(has) {
            return Err(type_error());
        }
        self.root(has)?;
        let keys = self.get_value(object, Key::Name(b"keys"), host)?;
        if !self.is_callable(keys) {
            return Err(type_error());
        }
        self.root(keys)?;
        Ok(SetRecord {
            object,
            size,
            has,
            keys,
        })
    }

    fn set_keys_iterator(&mut self, other: &SetRecord, host: &mut dyn Host) -> Run<V> {
        let iterator = self.callback(other.keys, other.object, &[], host)?;
        if !iterator.is_object() {
            return Err(type_error());
        }
        self.root(iterator)?;
        let next = self.get_value(iterator, Key::Name(b"next"), host)?;
        let record = self.record(
            K::IteratorRecord,
            &[iterator, next, V::UNDEFINED, V::bool(false)],
            None,
        )?;
        self.root(record)?;
        Ok(record)
    }

    fn set_has(&mut self, set: V, value: V) -> Run<bool> {
        Ok(self.probe(set, value)?.1.is_some())
    }

    fn set_remove(&mut self, set: V, value: V, host: &mut dyn Host) -> Run<()> {
        self.collection_method(Op::Delete, set, &[value], host)?;
        Ok(())
    }

    fn copy_set(&mut self, set: V) -> Run<V> {
        let bytes = self.state.heap.bytes(set)?.len();
        self.spend((bytes / 8) as u64)?;
        self.reserve(bytes)?;
        let words = self.state.heap.words(set)?.collect::<Vec<_>>();
        self.record(K::Set, &words, None)
    }

    fn set_over_own_values(
        &mut self,
        op: Op,
        set: V,
        result: V,
        other: &SetRecord,
        host: &mut dyn Host,
    ) -> Run<V> {
        let source = if op == Op::Difference { result } else { set };
        let scope = self.roots.len();
        let mut cursor = 0;
        loop {
            let (value, next) = self.next_row(source, cursor, 0)?;
            let Some(value) = value else { break };
            cursor = next;
            self.root(value)?;
            self.spend(1)?;
            let found = self.callback(other.has, other.object, &[value], host)?;
            match (op, self.builtin_truthy(found)) {
                (Op::Intersection, true) => self.insert_row(result, value, value)?,
                (Op::Difference, true) => self.set_remove(result, value, host)?,
                (Op::IsSubsetOf, false) | (Op::IsDisjointFrom, true) => {
                    return Ok(V::bool(false));
                }
                _ => {}
            }
            self.roots.truncate(scope);
        }
        Ok(result)
    }

    fn set_over_other_keys(
        &mut self,
        op: Op,
        set: V,
        result: V,
        iterator: V,
        host: &mut dyn Host,
    ) -> Run<V> {
        let scope = self.roots.len();
        while let Some(value) = self.iterator_take(iterator, true, host)? {
            self.root(value)?;
            self.spend(1)?;
            match op {
                Op::Union => self.insert_row(result, value, value)?,
                Op::Intersection => {
                    if self.set_has(set, value)? {
                        self.insert_row(result, value, value)?;
                    }
                }
                Op::Difference => self.set_remove(result, value, host)?,
                Op::SymmetricDifference => {
                    if self.set_has(set, value)? {
                        self.set_remove(result, value, host)?;
                    } else {
                        self.insert_row(result, value, value)?;
                    }
                }
                Op::IsSupersetOf | Op::IsDisjointFrom => {
                    if self.set_has(set, value)? == (op == Op::IsDisjointFrom) {
                        self.close_iterator_record(iterator, host)?;
                        return Ok(V::bool(false));
                    }
                }
                _ => return Err(type_error()),
            }
            self.roots.truncate(scope);
        }
        Ok(result)
    }

    pub(super) fn set_operation(
        &mut self,
        op: Op,
        set: V,
        other: V,
        host: &mut dyn Host,
    ) -> Run<V> {
        self.kind(set, K::Set)?;
        let other = self.set_record(other, host)?;
        let size = self.collection_size(set)? as f64;
        if (op == Op::IsSubsetOf && size > other.size)
            || (op == Op::IsSupersetOf && size < other.size)
        {
            return Ok(V::bool(false));
        }
        let own = match op {
            Op::IsSubsetOf => true,
            Op::Intersection | Op::Difference | Op::IsDisjointFrom => size <= other.size,
            _ => false,
        };
        let mut iterator = V::UNDEFINED;
        if matches!(op, Op::Union | Op::SymmetricDifference) {
            iterator = self.set_keys_iterator(&other, host)?;
        }
        let result = match op {
            Op::Union | Op::Difference | Op::SymmetricDifference => self.copy_set(set)?,
            Op::Intersection => self.collection_new(Op::NewSet, V::UNDEFINED, host)?,
            _ => V::bool(true),
        };
        self.root(result)?;
        if own {
            return self.set_over_own_values(op, set, result, &other, host);
        }
        if iterator == V::UNDEFINED {
            iterator = self.set_keys_iterator(&other, host)?;
        }
        self.set_over_other_keys(op, set, result, iterator, host)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    struct NoHost;
    impl Host for NoHost {
        fn call_sync(
            &mut self,
            _: u32,
            _: Vec<exact_js_vm_api::HostArg>,
        ) -> Result<exact_js_vm_api::HostValue, String> {
            Err("synchronous operation unavailable".into())
        }
        fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
            unreachable!()
        }
    }

    #[test]
    fn seeded_set_subset_reads_each_live_row_once() {
        for size in [8, 64] {
            let mut r = Realm::new(Default::default(), Default::default());
            let set = r
                .collection_new(Op::NewSet, V::UNDEFINED, &mut NoHost)
                .unwrap();
            r.root(set).unwrap();
            for i in 1..=size {
                r.insert_row(set, V::int(i), V::int(i)).unwrap();
            }
            let has = r.core_global(b"Boolean").unwrap();
            let other = SetRecord {
                object: V::UNDEFINED,
                size: f64::INFINITY,
                has,
                keys: V::UNDEFINED,
            };
            let run = |r: &mut Realm| {
                r.set_over_own_values(Op::IsSubsetOf, set, V::bool(true), &other, &mut NoHost)
            };
            let check = |work| work == 3 * size as u64;
            let before = r.fuel_spent();
            let start = Instant::now();
            assert_eq!(run(&mut r), Ok(V::bool(true)));
            let work = r.fuel_spent() - before;
            let elapsed = start.elapsed();
            assert!(check(work));
            // The same operation with its debits removed is refused.
            r.debit_scale = 0;
            let seed_start = r.fuel_spent();
            assert_eq!(run(&mut r), Ok(V::bool(true)));
            let seeded = r.fuel_spent() - seed_start;
            r.debit_scale = 1;
            assert!(!check(seeded));
            eprintln!("{size} set rows, {work} fuel, {elapsed:?}, seed refused {seeded}");
        }
    }
}
