use super::*;
use core_builtin::{arg, range};
use exact_js_builtins_core::{clamp_index, Operation};
use heap::type_error;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TypedArrayMethod {
    At,
    CopyWithin,
    Every,
    Filter,
    Find,
    FindIndex,
    FindLast,
    FindLastIndex,
    ForEach,
    Includes,
    IndexOf,
    Join,
    LastIndexOf,
    Map,
    Reduce,
    ReduceRight,
    Reverse,
    Some,
    Sort,
    ToReversed,
    ToSorted,
    ToString,
    With,
}

use TypedArrayMethod as Op;
impl Realm {
    /// ECMA-262 §23.2.3. These methods validate the receiver and read its
    /// internal length before coercion or user callbacks.
    pub fn typed_array_method(
        &mut self,
        method: Op,
        receiver: V,
        args: &[V],
        host: &mut dyn Host,
        width: usize,
    ) -> Run<V> {
        if method == Op::ToString {
            return self.array_method(Operation::ToString, receiver, args, host);
        }
        let (view, bytes) = self.view_bytes(receiver)?;
        if view.kind == 1 || bytes.is_none() {
            return Err(type_error());
        }
        let n = view.length as usize;
        let x = arg(args, 0);
        let y = arg(args, 1);
        let provider = self.typed()?;
        let backwards_index = |i: usize| n - i - 1;
        match method {
            Op::Join => self.join(receiver, n as u64, x, host),
            Op::At => {
                let index = self.typed_relative(x, n, host)?;
                if index < 0. || index >= n as f64 {
                    return Ok(V::UNDEFINED);
                }
                self.spend(1)?;
                Ok(provider
                    .read_value(self, receiver, index as usize)?
                    .unwrap_or(V::UNDEFINED))
            }
            Op::Includes | Op::IndexOf | Op::LastIndexOf => {
                let backwards = method == Op::LastIndexOf;
                let includes = method == Op::Includes;
                let missing = if includes { V::bool(false) } else { V::int(-1) };
                if n == 0 {
                    return Ok(missing);
                }
                let from = if args.len() > 1 {
                    self.typed_relative(y, n, host)?
                } else if backwards {
                    n as f64 - 1.
                } else {
                    0.
                };
                let scope = self.roots.len();
                for i in 0..n {
                    let index = if backwards {
                        if from < 0. {
                            break;
                        }
                        let start = (from as usize).min(n - 1);
                        let Some(index) = start.checked_sub(i) else {
                            break;
                        };
                        index
                    } else {
                        let Some(index) = (from.max(0.) as usize).checked_add(i).filter(|&k| k < n)
                        else {
                            break;
                        };
                        index
                    };
                    self.spend(1)?;
                    let value = provider.read_value(self, receiver, index)?;
                    if let Some(value) = value.or(includes.then_some(V::UNDEFINED)) {
                        if self.equal(x, value)?
                            || includes
                                && x.as_number().is_some_and(f64::is_nan)
                                && value.as_number().is_some_and(f64::is_nan)
                        {
                            return Ok(if includes {
                                V::bool(true)
                            } else {
                                V::number(index as f64)
                            });
                        }
                    }
                    self.roots.truncate(scope);
                }
                Ok(missing)
            }
            Op::CopyWithin => {
                // ECMA-262 §23.2.3.6: a nonzero count witnesses the view again
                // and copies only where source and target are both inside it.
                let to = clamp_index(self.to_integer_or_infinity(x, host)?, n);
                let from = clamp_index(self.to_integer_or_infinity(y, host)?, n);
                let end = if arg(args, 2) == V::UNDEFINED {
                    n
                } else {
                    clamp_index(self.to_integer_or_infinity(args[2], host)?, n)
                };
                let count = end.saturating_sub(from).min(n - to);
                if count == 0 {
                    return Ok(receiver);
                }
                let (now, bytes) = self.view_bytes(receiver)?;
                if bytes.is_none() {
                    return Err(type_error());
                }
                let len = now.length as usize;
                let count = count
                    .min(len.saturating_sub(from))
                    .min(len.saturating_sub(to));
                let base = now.offset as usize;
                for done in (0..count).step_by(4096) {
                    self.spend((count - done).min(4096) as u64)?;
                }
                if count != 0 {
                    let start = base + from * width;
                    let data = self.writable_buffer(now.buffer)?;
                    if base + len * width > data.len() {
                        return Err(type_error());
                    }
                    data.copy_within(start..start + count * width, base + to * width);
                }
                Ok(receiver)
            }
            Op::Reverse | Op::ToReversed | Op::Sort | Op::ToSorted | Op::With => {
                if matches!(method, Op::Sort | Op::ToSorted)
                    && x != V::UNDEFINED
                    && !self.is_callable(x)
                {
                    return Err(type_error());
                }
                // ECMA-262 §23.2.3.36: the replacement converts before the
                // index is validated against the current view.
                let mut y = y;
                let replacement = if method == Op::With {
                    let i = self.typed_relative(x, n, host)?;
                    y = self.typed_element_value(view.kind, y, host)?;
                    self.root(y)?;
                    let (now, bytes) = self.view_bytes(receiver)?;
                    if bytes.is_none() || i < 0. || i >= now.length as f64 {
                        return Err(range());
                    }
                    Some(i as usize)
                } else {
                    None
                };
                let result = if matches!(method, Op::Reverse | Op::Sort) {
                    receiver
                } else {
                    self.typed_species_create(
                        receiver,
                        view.kind,
                        &[V::number(n as f64)],
                        false,
                        host,
                    )?
                };
                let scope = self.roots.len();
                // The value vector stays live across the comparator.
                self.scratch_scope(n.checked_mul(8).ok_or_else(oom)?, |realm| {
                    let mut values = Vec::with_capacity(n);
                    for i in 0..n {
                        realm.spend(1)?;
                        let index = if matches!(method, Op::Reverse | Op::ToReversed) {
                            backwards_index(i)
                        } else {
                            i
                        };
                        let v = if replacement == Some(i) {
                            y
                        } else {
                            provider
                                .read_value(realm, receiver, index)?
                                .unwrap_or(V::UNDEFINED)
                        };
                        realm.root(v)?;
                        values.push(v);
                    }
                    if matches!(method, Op::Sort | Op::ToSorted) {
                        realm.merge_sort(&mut values, |realm, a, b| {
                            if x != V::UNDEFINED {
                                return realm.sort_callback(x, a, b, host);
                            }
                            if let (Some(a), Some(b)) = (a.as_number(), b.as_number()) {
                                return Ok(a.total_cmp(&b).is_le());
                            }
                            Ok(realm
                                .bigint_order(a, b, false, host)?
                                .is_some_and(|order| order.is_le()))
                        })?;
                    }
                    for (index, v) in values.into_iter().enumerate() {
                        realm.spend(1)?;
                        provider.write(realm, result, index, v, host)?;
                    }
                    Ok(())
                })?;
                self.roots.truncate(scope);
                Ok(result)
            }
            _ => self.typed_callback_method(method, receiver, view, args, host),
        }
    }

    fn typed_relative(&mut self, value: V, len: usize, host: &mut dyn Host) -> Run<f64> {
        let index = self.to_integer_or_infinity(value, host)?;
        Ok(if index < 0. {
            len as f64 + index
        } else {
            index
        })
    }

    fn typed_callback_method(
        &mut self,
        method: Op,
        receiver: V,
        view: BufferView,
        args: &[V],
        host: &mut dyn Host,
    ) -> Run<V> {
        let callback = arg(args, 0);
        if !self.is_callable(callback) {
            return Err(type_error());
        }
        let arg1 = arg(args, 1);
        let n = view.length as usize;
        let provider = self.typed()?;
        let reverse = matches!(method, Op::FindLast | Op::FindLastIndex | Op::ReduceRight);
        let reduce = matches!(method, Op::Reduce | Op::ReduceRight);
        let result = if method == Op::Map {
            self.typed_species_create(receiver, view.kind, &[V::number(n as f64)], true, host)?
        } else {
            V::UNDEFINED
        };
        let base = self.roots.len();
        let mut accumulator = args.get(1).copied();
        if reduce {
            self.root(accumulator.unwrap_or(V::UNDEFINED))?;
        }
        for i in 0..n {
            let scope = self.roots.len();
            let i = if reverse { n - i - 1 } else { i };
            self.spend(1)?;
            let value = provider
                .read_value(self, receiver, i)?
                .unwrap_or(V::UNDEFINED);
            self.root(value)?;
            let index = V::number(i as f64);
            if reduce {
                let next = match accumulator {
                    Some(previous) => self.callback(
                        callback,
                        V::UNDEFINED,
                        &[previous, value, index, receiver],
                        host,
                    )?,
                    None => value,
                };
                self.roots[base] = next;
                self.roots.truncate(scope);
                accumulator = Some(next);
                continue;
            }
            let answer = self.callback(callback, arg1, &[value, index, receiver], host)?;
            let truthy = self.builtin_truthy(answer);
            match method {
                Op::Map => {
                    self.root(answer)?;
                    provider.write(self, result, i, answer, host)?;
                }
                Op::Filter if truthy => {
                    self.roots.truncate(scope);
                    self.root(value)?;
                    continue;
                }
                Op::Find | Op::FindLast if truthy => return Ok(value),
                Op::FindIndex | Op::FindLastIndex if truthy => return Ok(index),
                Op::Every if !truthy => return Ok(V::bool(false)),
                Op::Some if truthy => return Ok(V::bool(true)),
                _ => {}
            }
            self.roots.truncate(scope);
        }
        match method {
            Op::Map => Ok(result),
            Op::Filter => {
                let end = self.roots.len();
                let length = [V::number((end - base) as f64)];
                let result = self.typed_species_create(receiver, view.kind, &length, true, host)?;
                for i in base..end {
                    self.spend(1)?;
                    provider.write(self, result, i - base, self.roots[i], host)?;
                }
                Ok(result)
            }
            Op::FindIndex | Op::FindLastIndex => Ok(V::int(-1)),
            Op::Some | Op::Every => Ok(V::bool(method == Op::Every)),
            Op::Reduce | Op::ReduceRight => accumulator.ok_or_else(type_error),
            _ => Ok(V::UNDEFINED),
        }
    }
}
