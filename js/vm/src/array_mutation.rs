use super::*;
use core_builtin::{arg, range};
use descriptors::{CONFIGURE, ENUMERATE, WRITE};
use exact_js_builtins_core::{clamp_index, Operation as Op};
use heap::type_error;
use seam::Key;

impl Realm {
    fn relative_array_argument(
        &mut self,
        args: &[V],
        index: usize,
        length: usize,
        default: usize,
        host: &mut dyn Host,
    ) -> Run<usize> {
        match args.get(index).copied().filter(|&v| v != V::UNDEFINED) {
            Some(value) => Ok(clamp_index(
                self.to_integer_or_infinity(value, host)?,
                length,
            )),
            None => Ok(default),
        }
    }

    fn indexed_key(&mut self, index: usize) -> Run<V> {
        self.key_value(Key::Word(V::number(index as f64)))
    }

    fn array_store(&mut self, object: V, key: V, value: V, host: &mut dyn Host) -> Run<()> {
        if object.handle_id(K::TypedArray).is_some() && self.element_index(key)?.is_some() {
            if !self.internal_set(object, key, value, object, host)? {
                return Err(type_error());
            }
            return Ok(());
        }
        self.assign_property(object, key, value, host)
    }

    fn array_delete(&mut self, object: V, key: V, host: &mut dyn Host) -> Run<()> {
        if self.internal_delete(object, key, host)? {
            Ok(())
        } else {
            Err(type_error())
        }
    }

    fn move_index(&mut self, object: V, from: usize, to: usize, host: &mut dyn Host) -> Run<()> {
        self.spend(1)?;
        let source = self.indexed_key(from)?;
        let present = self.has_property(object, Key::Word(source), host)?;
        if present {
            let value = self.get_value(object, Key::Word(source), host)?;
            self.root(value)?;
            let destination = self.indexed_key(to)?;
            self.array_store(object, destination, value, host)
        } else {
            let destination = self.indexed_key(to)?;
            self.array_delete(object, destination, host)
        }
    }

    fn copy_within(&mut self, object: V, length: usize, args: &[V], host: &mut dyn Host) -> Run<V> {
        let to = self.relative_array_argument(args, 0, length, 0, host)?;
        let from = self.relative_array_argument(args, 1, length, 0, host)?;
        let end = self.relative_array_argument(args, 2, length, length, host)?;
        let count = end.saturating_sub(from).min(length - to);
        let backwards = from < to && to - from < count;
        let scope = self.roots.len();
        for i in 0..count {
            let i = if backwards { count - i - 1 } else { i };
            self.move_index(object, from + i, to + i, host)?;
            self.roots.truncate(scope);
        }
        Ok(object)
    }

    fn copy_array_range(
        &mut self,
        object: V,
        start: usize,
        count: usize,
        host: &mut dyn Host,
    ) -> Run<V> {
        let species = self.array_species(object, count, host)?;
        if let Some(result) = species {
            let scope = self.roots.len();
            for i in 0..count {
                self.spend(1)?;
                let source = self.indexed_key(start + i)?;
                if self.has_property(object, Key::Word(source), host)? {
                    let value = self.get_value(object, Key::Word(source), host)?;
                    self.root(value)?;
                    let target = self.indexed_key(i)?;
                    self.define_class_data(
                        result,
                        target,
                        value,
                        CONFIGURE | ENUMERATE | WRITE,
                        host,
                    )?;
                }
                self.roots.truncate(scope);
            }
            let length = self.key_value(Key::Name(b"length"))?;
            self.array_store(result, length, V::number(count as f64), host)?;
            return Ok(result);
        }

        let start_roots = self.roots.len();
        for i in 0..count {
            self.spend(1)?;
            let scope = self.roots.len();
            let key = self.indexed_key(start + i)?;
            let value = if self.has_property(object, Key::Word(key), host)? {
                self.get_value(object, Key::Word(key), host)?
            } else {
                V::HOLE
            };
            self.roots.truncate(scope);
            self.root(value)?;
        }
        self.record_roots(K::Array, start_roots, None)
    }

    fn splice_array(
        &mut self,
        object: V,
        length: usize,
        args: &[V],
        host: &mut dyn Host,
    ) -> Run<V> {
        let start = self.relative_array_argument(args, 0, length, 0, host)?;
        let delete = match args.len() {
            0 => 0,
            1 => length - start,
            _ => self
                .to_integer_or_infinity(args[1], host)?
                .max(0.)
                .min((length - start) as f64) as usize,
        };
        let insert = args.get(2..).unwrap_or_default();
        let final_length = (length - delete)
            .checked_add(insert.len())
            .ok_or_else(type_error)?;
        if final_length as u64 > 9_007_199_254_740_991 {
            return Err(type_error());
        }
        let removed = self.copy_array_range(object, start, delete, host)?;
        self.root(removed)?;
        let scope = self.roots.len();
        if insert.len() < delete {
            for i in start..length - delete {
                self.move_index(object, i + delete, i + insert.len(), host)?;
                self.roots.truncate(scope);
            }
            for i in (final_length..length).rev() {
                self.spend(1)?;
                let key = self.indexed_key(i)?;
                self.array_delete(object, key, host)?;
                self.roots.truncate(scope);
            }
        } else if insert.len() > delete {
            for i in (start..length - delete).rev() {
                self.move_index(object, i + delete, i + insert.len(), host)?;
                self.roots.truncate(scope);
            }
        }

        for (i, &item) in insert.iter().enumerate() {
            self.spend(1)?;
            let key = self.indexed_key(start + i)?;
            self.array_store(object, key, item, host)?;
            self.roots.truncate(scope);
        }
        let key = self.key_value(Key::Name(b"length"))?;
        self.array_store(object, key, V::number(final_length as f64), host)?;
        Ok(removed)
    }

    fn to_sorted_array(
        &mut self,
        object: V,
        length: usize,
        compare: V,
        host: &mut dyn Host,
    ) -> Run<V> {
        if length > u32::MAX as usize {
            return Err(range());
        }
        let mut items = Vec::new();
        for i in 0..length {
            self.spend(1)?;
            let value = self.builtin_indexed_value(object, i, host)?;
            self.root(value)?;
            self.reserve((i + 1).checked_mul(16).ok_or_else(oom)?)?;
            items.push(value);
        }
        self.sorted(&mut items, compare, host)?;
        self.record(K::Array, &items, None)
    }

    pub(super) fn array_mutation(
        &mut self,
        method: Op,
        receiver: V,
        args: &[V],
        host: &mut dyn Host,
    ) -> Run<V> {
        let compare = arg(args, 0);
        if method == Op::ToSorted && compare != V::UNDEFINED && !self.is_callable(compare) {
            return Err(type_error());
        }
        let object = self.to_object(receiver)?;
        self.root(object)?;
        let length = self.array_like_length(object, host)?;
        match method {
            Op::CopyWithin => self.copy_within(object, length, args, host),
            Op::Splice => self.splice_array(object, length, args, host),
            Op::Slice => {
                let start = self.relative_array_argument(args, 0, length, 0, host)?;
                let end = self.relative_array_argument(args, 1, length, length, host)?;
                self.copy_array_range(object, start, end.saturating_sub(start), host)
            }
            Op::Fill => {
                let start = self.relative_array_argument(args, 1, length, 0, host)?;
                let end = self.relative_array_argument(args, 2, length, length, host)?;
                let scope = self.roots.len();
                for i in start..end {
                    self.spend(1)?;
                    let key = self.indexed_key(i)?;
                    self.array_store(object, key, arg(args, 0), host)?;
                    self.roots.truncate(scope);
                }
                Ok(object)
            }
            Op::ToSorted => self.to_sorted_array(object, length, compare, host),
            _ => Err(type_error()),
        }
    }
}

impl Realm {
    pub(super) fn array_locale_string(
        &mut self,
        receiver: V,
        args: &[V],
        length: Option<usize>,
        host: &mut dyn Host,
    ) -> Run<V> {
        let object = self.to_object(receiver)?;
        self.root(object)?;
        let length = match length {
            Some(length) => length,
            None => self.array_like_length(object, host)?,
        };
        let mut output = Vec::new();
        let scope = self.roots.len();
        for i in 0..length {
            self.spend(1)?;
            if i != 0 {
                self.extend_units(&mut output, &[b',' as u16])?;
            }
            let value = self.builtin_indexed_value(object, i, host)?;
            self.root(value)?;
            if !matches!(value, V::UNDEFINED | V::NULL) {
                let method = self.get_value(value, Key::Name(b"toLocaleString"), host)?;
                let text = self.callback(method, value, &args[..args.len().min(2)], host)?;
                let text = self.to_string(text, host)?;
                let units = self.units_of(text)?;
                self.extend_units(&mut output, &units)?;
            }
            self.roots.truncate(scope);
        }
        self.from_units(&output)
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
    fn seeded_copy_within_counts_moves_and_preserves_overlap() {
        for n in [8, 64] {
            let mut r = Realm::new(Default::default(), Default::default());
            let source = (0..n).map(V::int).collect::<Vec<_>>();
            let array = r.record(K::Array, &source, None).unwrap();
            r.root(array).unwrap();
            let start = Instant::now();
            let before = r.fuel_spent();
            let args = [V::int(1), V::int(0)];
            r.copy_within(array, n as usize, &args, &mut NoHost)
                .unwrap();
            let work = r.fuel_spent() - before;
            let elapsed = start.elapsed();
            let digits = |index: i32| if index < 10 { 1 } else { 2 };
            let bound = (0..n - 1)
                .map(|i| 4 + digits(i) + digits(i + 1))
                .sum::<u64>();
            assert_eq!(work, bound);
            assert_eq!(r.element(array, 1).unwrap(), Some(V::int(0)));
            assert_eq!(
                r.element(array, n as usize - 1).unwrap(),
                Some(V::int(n - 2))
            );
            // The same move with its debits removed is refused.
            r.debit_scale = 0;
            let seed_start = r.fuel_spent();
            r.copy_within(array, n as usize, &args, &mut NoHost)
                .unwrap();
            let seeded = r.fuel_spent() - seed_start;
            r.debit_scale = 1;
            assert_ne!(seeded, bound);
            eprintln!("{n} elements, {work} fuel, {elapsed:?}, seed refused {seeded}");
        }
    }
}
