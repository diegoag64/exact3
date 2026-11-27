use super::*;
use core_builtin::arg;
use exact_js_builtins_core::Operation as Op;
use heap::type_error;
use seam::Key;

const WRAPPER_PROTOTYPE: u32 = (1 << 18) | 8;
const HELPER_PROTOTYPE: u32 = (1 << 18) | 9;
const HELPER_STATE: &[u8] = b"iteratorHelper";
const WRAPPED_RECORD: &[u8] = b"iteratorRecord";

impl Realm {
    fn iterator_direct(&mut self, iterator: V, host: &mut dyn Host) -> Run<V> {
        if !iterator.is_object() {
            return Err(type_error());
        }
        let next = self.get_value(iterator, Key::Name(b"next"), host)?;
        self.record(
            K::IteratorRecord,
            &[iterator, next, V::UNDEFINED, V::bool(false)],
            None,
        )
    }

    fn iterator_flattenable(&mut self, input: V, strings: bool, host: &mut dyn Host) -> Run<V> {
        if !(input.is_object() || strings && input.handle_id(K::String).is_some()) {
            return Err(type_error());
        }
        let key = self.well_known_symbol(b"iterator")?;
        let method = self.get_value(input, Key::Word(key), host)?;
        let iterator = if matches!(method, V::UNDEFINED | V::NULL) {
            input
        } else {
            self.callback(method, input, &[], host)?
        };
        self.root(iterator)?;
        self.iterator_direct(iterator, host)
    }

    /// ECMA-262 §27.1. Cache next when taking the iterator record.
    pub(super) fn iterator_from(&mut self, input: V, host: &mut dyn Host) -> Run<V> {
        let record = self.iterator_flattenable(input, true, host)?;
        self.root(record)?;
        let iterator = self.word(record, K::IteratorRecord, 0)?;
        let base = self.iterator_prototype(false)?;
        // A proxy's trap can answer a fresh prototype held nowhere else; the
        // walk keeps the current one in a root slot it replaces.
        let slot = self.roots.len();
        let mut parent = self.internal_proto(iterator, host)?;
        self.root(parent)?;
        while parent != V::NULL {
            self.spend(1)?;
            if parent == base {
                return Ok(iterator);
            }
            parent = self.internal_proto(parent, host)?;
            self.roots[slot] = parent;
        }
        self.iterator_wrapper(
            base,
            WRAPPER_PROTOTYPE,
            "iterator-wrapper",
            WRAPPED_RECORD,
            record,
        )
    }

    fn iterator_wrapper(
        &mut self,
        base: V,
        key: u32,
        group: &str,
        field: &[u8],
        state: V,
    ) -> Run<V> {
        let prototype = if let Some(&prototype) = self.state.intrinsics.get(&key) {
            prototype
        } else {
            let object = self.instance(base)?;
            self.root(object)?;
            let own = self.own_object(object)?;
            self.install_core_members(own, group)?;
            self.remember_intrinsic(key, object)?;
            object
        };
        let wrapper = self.instance(prototype)?;
        self.root(wrapper)?;
        let bag = self.private_bag(wrapper)?;
        self.named_hidden(bag, field, state)?;
        Ok(wrapper)
    }

    fn iterator_private(&mut self, receiver: V, field: &[u8]) -> Run<V> {
        let bag = receiver
            .reference()
            .and_then(|(_, id)| self.state.private.get(&id))
            .copied()
            .ok_or_else(type_error)?;
        self.property(bag, Key::Name(field))?
            .map(|(_, value)| value)
            .ok_or_else(type_error)
    }

    pub(super) fn iterator_wrapper_method(
        &mut self,
        method: Op,
        receiver: V,
        host: &mut dyn Host,
    ) -> Run<V> {
        let record = self.iterator_private(receiver, WRAPPED_RECORD)?;
        if method == Op::Next {
            self.iterator_next_result(record, host)
        } else {
            let iterator = self.word(record, K::IteratorRecord, 0)?;
            let close = self.get_value(iterator, Key::Name(b"return"), host)?;
            if matches!(close, V::NULL | V::UNDEFINED) {
                self.iterator_result(V::UNDEFINED, true)
            } else {
                self.callback(close, iterator, &[], host)
            }
        }
    }

    pub(super) fn iterator_lazy(
        &mut self,
        method: Op,
        receiver: V,
        argument: V,
        host: &mut dyn Host,
    ) -> Run<V> {
        if !receiver.is_object() {
            return Err(type_error());
        }
        let param = if matches!(method, Op::Take | Op::Drop) {
            // ECMA-262 §27.1.4.1 and §27.1.4.12: IfAbruptCloseIterator closes
            // the source and keeps the conversion's exception.
            let number = match self.to_number(argument, host) {
                Ok(number) => number,
                Err(error @ Failure::Thrown(_)) => {
                    let pending = self.thrown.take();
                    if let Some(value) = pending {
                        self.root(value)?;
                    }
                    let closed = self.iterator_bad_argument(receiver, error, host);
                    self.thrown = pending;
                    return closed;
                }
                Err(error) => return Err(error),
            };
            let number = number.trunc();
            if number.is_nan() || number < 0. {
                return self.iterator_bad_argument(receiver, core_builtin::range(), host);
            }
            V::number(number)
        } else if self.is_callable(argument) {
            argument
        } else {
            return self.iterator_bad_argument(receiver, type_error(), host);
        };
        let record = self.iterator_direct(receiver, host)?;
        self.root(record)?;
        let operation =
            V::builtin("iterator-prototype", method.name().as_bytes()).ok_or_else(type_error)?;
        let words = [
            record,
            operation,
            param,
            V::int(0),
            V::bool(false),
            V::UNDEFINED,
        ];
        let count = if method == Op::FlatMap { 6 } else { 5 };
        let state = self.record(K::Array, &words[..count], None)?;
        self.root(state)?;
        let base = self.iterator_prototype(false)?;
        self.iterator_wrapper(
            base,
            HELPER_PROTOTYPE,
            "iterator-helper",
            HELPER_STATE,
            state,
        )
    }

    fn iterator_bad_argument(
        &mut self,
        receiver: V,
        error: Failure,
        host: &mut dyn Host,
    ) -> Run<V> {
        let record = self.record(
            K::IteratorRecord,
            &[receiver, V::UNDEFINED, V::UNDEFINED, V::bool(false)],
            None,
        )?;
        self.root(record)?;
        self.close_after_rejection(record, host)?;
        Err(error)
    }

    pub(super) fn iterator_helper_method(
        &mut self,
        method: Op,
        receiver: V,
        host: &mut dyn Host,
    ) -> Run<V> {
        let state = self.iterator_private(receiver, HELPER_STATE)?;
        if self.word(state, K::Array, 4)? == V::bool(true) {
            return Err(type_error());
        }
        let record = self.word(state, K::Array, 0)?;
        let (_, op) = self
            .word(state, K::Array, 1)?
            .core_operation()
            .ok_or_else(type_error)?;
        self.state.heap.set_word(state, 4, V::bool(true))?;
        let result = if method == Op::IteratorReturn {
            self.close_iterator_helper(state, record, op, host)
                .map(|_| None)
        } else if op == Op::FlatMap {
            self.iterator_flat_map_next(state, record, host)
        } else {
            self.iterator_helper_next(state, record, op, host)
        };
        self.state.heap.set_word(state, 4, V::bool(false))?;
        let item = result?;
        self.iterator_result(item.unwrap_or(V::UNDEFINED), item.is_none())
    }

    fn close_iterator_helper(
        &mut self,
        state: V,
        record: V,
        op: Op,
        host: &mut dyn Host,
    ) -> Run<V> {
        if op == Op::FlatMap {
            let inner = self.word(state, K::Array, 5)?;
            if inner != V::UNDEFINED {
                self.root(inner)?;
                self.state.heap.set_word(state, 5, V::UNDEFINED)?;
                let result = self.close_iterator_record(inner, host);
                self.iterator_abrupt(record, result, host)?;
            }
        }
        self.close_iterator_record(record, host)
    }

    fn iterator_flat_map_next(
        &mut self,
        state: V,
        record: V,
        host: &mut dyn Host,
    ) -> Run<Option<V>> {
        let scope = self.roots.len();
        loop {
            let inner = self.word(state, K::Array, 5)?;
            if inner != V::UNDEFINED {
                let result = self.iterator_take(inner, true, host);
                self.roots.truncate(scope);
                if let Ok(Some(value)) = result {
                    return Ok(Some(value));
                }
                self.state.heap.set_word(state, 5, V::UNDEFINED)?;
                self.iterator_abrupt(record, result, host)?;
            }
            let Some(item) = self.iterator_take(record, true, host)? else {
                return Ok(None);
            };
            self.root(item)?;
            let at = self.word(state, K::Array, 3)?;
            let mapper = self.word(state, K::Array, 2)?;
            let mapped = self.iterator_callback(record, mapper, &[item, at], host)?;
            self.root(mapped)?;
            let result = self.iterator_flattenable(mapped, false, host);
            let inner = self.iterator_abrupt(record, result, host)?;
            self.state.heap.set_word(state, 5, inner)?;
            self.state.heap.set_word(
                state,
                3,
                V::number(at.as_number().ok_or_else(type_error)? + 1.),
            )?;
            self.roots.truncate(scope);
        }
    }

    fn iterator_helper_next(
        &mut self,
        state: V,
        record: V,
        op: Op,
        host: &mut dyn Host,
    ) -> Run<Option<V>> {
        let mut param = self.word(state, K::Array, 2)?;
        let scope = self.roots.len();
        if op == Op::Drop {
            while param != V::int(0) && param.as_number() != Some(0.) {
                let step = self.iterator_take(record, false, host)?;
                self.roots.truncate(scope);
                if step.is_none() {
                    return Ok(None);
                }
                param = V::number(param.as_number().ok_or_else(type_error)? - 1.);
            }
            self.state.heap.set_word(state, 2, V::int(0))?;
        }
        if op == Op::Take && param.as_number() == Some(0.) {
            self.close_iterator_record(record, host)?;
            return Ok(None);
        }
        loop {
            let item = self.iterator_take(record, true, host)?;
            self.roots.truncate(scope);
            let Some(item) = item else { return Ok(None) };
            self.root(item)?;
            match op {
                Op::Drop => return Ok(Some(item)),
                Op::Take => {
                    self.state.heap.set_word(
                        state,
                        2,
                        V::number(param.as_number().ok_or_else(type_error)? - 1.),
                    )?;
                    return Ok(Some(item));
                }
                _ => {
                    let at = self.word(state, K::Array, 3)?;
                    self.state.heap.set_word(
                        state,
                        3,
                        V::number(at.as_number().ok_or_else(type_error)? + 1.),
                    )?;
                    let result = self.iterator_callback(record, param, &[item, at], host)?;
                    if op == Op::Map {
                        return Ok(Some(result));
                    }
                    if self.builtin_truthy(result) {
                        return Ok(Some(item));
                    }
                }
            }
            self.roots.truncate(scope);
        }
    }

    fn iterator_callback(
        &mut self,
        record: V,
        callback: V,
        arguments: &[V],
        host: &mut dyn Host,
    ) -> Run<V> {
        let result = self.callback(callback, V::UNDEFINED, arguments, host);
        self.iterator_abrupt(record, result, host)
    }

    fn iterator_abrupt<T>(&mut self, record: V, result: Run<T>, host: &mut dyn Host) -> Run<T> {
        match result {
            Err(error @ Failure::Thrown(_)) => {
                let thrown = self.thrown.take();
                if let Some(thrown) = thrown {
                    self.root(thrown)?;
                }
                self.close_after_rejection(record, host)?;
                self.thrown = thrown;
                Err(error)
            }
            result => result,
        }
    }

    /// ECMA-262 §27.1.3.3. The consuming helpers each take one step per
    /// element, with one final step for completion or one close on exit.
    pub(super) fn iterator_consume(
        &mut self,
        method: Op,
        receiver: V,
        args: &[V],
        host: &mut dyn Host,
    ) -> Run<V> {
        let callback = arg(args, 0);
        let collect = method == Op::IteratorToArray;
        if !receiver.is_object() {
            return Err(type_error());
        }
        if !collect && !self.is_callable(callback) {
            return self.iterator_bad_argument(receiver, type_error(), host);
        }
        let record = self.iterator_direct(receiver, host)?;
        self.root(record)?;
        let start = self.roots.len();
        let mut value = args.get(1).copied();
        let mut index = 0u64;
        if method == Op::Reduce {
            if value.is_none() {
                value = self.iterator_take(record, true, host)?;
                index = 1;
            }
            self.root(value.ok_or_else(type_error)?)?;
        }
        loop {
            let scope = self.roots.len();
            let next = self.iterator_take(record, true, host)?;
            self.roots.truncate(scope);
            let Some(item) = next else { break };
            self.root(item)?;
            if collect {
                continue;
            }
            let at = V::number(index as f64);
            let reduced = [value.unwrap_or(V::UNDEFINED), item, at];
            let pair = [item, at];
            let arguments = if method == Op::Reduce {
                reduced.as_slice()
            } else {
                pair.as_slice()
            };
            let result = self.iterator_callback(record, callback, arguments, host)?;
            let truthy = self.builtin_truthy(result);
            if method == Op::Reduce {
                self.roots[start] = result;
                value = Some(result);
            } else if method == Op::Every && !truthy
                || matches!(method, Op::Some | Op::Find) && truthy
            {
                self.close_iterator_record(record, host)?;
                return Ok(if method == Op::Find {
                    item
                } else {
                    V::bool(truthy)
                });
            }
            self.roots.truncate(scope);
            index += 1;
        }
        match method {
            Op::IteratorToArray => {
                self.spend((self.roots.len() - start) as u64)?;
                self.record_roots(K::Array, start, None)
            }
            Op::Reduce => value.ok_or_else(type_error),
            Op::Every | Op::Some => Ok(V::bool(method == Op::Every)),
            _ => Ok(V::UNDEFINED),
        }
    }
}
