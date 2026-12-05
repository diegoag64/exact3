pub fn builtin_weakmap_ctor(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let init_arg = args.first().copied().unwrap_or(Value::UNDEFINED);
    let saved = vm.push_root(init_arg);
    let wp = vm.roots.intrinsics.weakmap_proto;
    let wm = alloc_collection(vm, CellKind::WeakMap, wp).map_err(|_| {
        vm.pop_roots(saved);
        vm.make_range_error("Out of memory")
    })?;
    let wm_root = vm.push_root(Value::from_object(wm));
    let init = vm.root_at(saved);
    let wm_val = vm.root_at(wm_root);
    crate::iter_ops::populate_collection_from_iterable(vm, wm_val, init, true, "set")
        .inspect_err(|_| vm.pop_roots(saved))?;
    let out = vm.root_at(wm_root);
    vm.pop_roots(saved);
    Ok(out)
}

pub fn builtin_weakset_ctor(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let init_arg = args.first().copied().unwrap_or(Value::UNDEFINED);
    let saved = vm.push_root(init_arg);
    let wp = vm.roots.intrinsics.weakset_proto;
    let ws = alloc_collection(vm, CellKind::WeakSet, wp).map_err(|_| {
        vm.pop_roots(saved);
        vm.make_range_error("Out of memory")
    })?;
    let ws_root = vm.push_root(Value::from_object(ws));
    let init = vm.root_at(saved);
    let ws_val = vm.root_at(ws_root);
    crate::iter_ops::populate_collection_from_iterable(vm, ws_val, init, false, "add")
        .inspect_err(|_| vm.pop_roots(saved))?;
    let out = vm.root_at(ws_root);
    vm.pop_roots(saved);
    Ok(out)
}

/// ES2024 `Map.groupBy(items, callbackfn)` with per-item stepping and `IteratorClose` on throw.
pub fn builtin_map_group_by(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let items_arg = args.first().copied().unwrap_or(Value::UNDEFINED);
    let cb = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    if !crate::proxy::is_callable(vm, cb) {
        return Err(vm.make_type_error("Map.groupBy callback is not a function"));
    }
    let mut scope = vm.root_scope();
    let h_items = scope.root(items_arg);
    let h_cb = scope.root(cb);
    let iter_key = symbol_to_prop_key(SYM_ITERATOR);
    let a_iter = scope.vm().roots.atoms.intern(&iter_key);
    let iv = scope.get(h_items);
    if iv.is_null() || iv.is_undefined() {
        return Err(scope
            .vm()
            .make_type_error("Cannot convert undefined or null to object"));
    }
    let iter_fn = get_prop_result(scope.vm(), iv, a_iter, None)?;
    if !crate::proxy::is_callable(scope.vm_ref(), iter_fn) {
        return Err(scope.vm().make_type_error("Value is not iterable"));
    }
    let iv = scope.get(h_items);
    let iter = scope.vm().call_value(iter_fn, iv, &[])?;
    if !iter.is_object() {
        return Err(scope.vm().make_type_error("Iterator must be an object"));
    }
    let h_iter = scope.root(iter);
    let a_next = scope.vm().roots.atoms.intern("next");
    let a_done = scope.vm().roots.atoms.intern("done");
    let a_val = scope.vm().roots.atoms.intern("value");
    let it_v = scope.get(h_iter);
    let next_fn = get_prop_result(scope.vm(), it_v, a_next, None)?;
    if !crate::proxy::is_callable(scope.vm_ref(), next_fn) {
        return Err(scope.vm().make_type_error("Iterator next is not callable"));
    }
    let h_next = scope.root(next_fn);
    let mp = scope.vm_ref().roots.intrinsics.map_proto;
    let map_ptr = alloc_collection(scope.vm(), CellKind::Map, mp)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_map = scope.root(Value::from_object(map_ptr));
    let mut k_idx: u64 = 0;
    loop {
        let nf = scope.get(h_next);
        let it_v = scope.get(h_iter);
        let res = scope.vm().call_value(nf, it_v, &[])?;
        if !res.is_object() {
            return Err(scope
                .vm()
                .make_type_error("Iterator result is not an object"));
        }
        let h_res = scope.root(res);
        let done = get_prop_result(scope.vm(), res, a_done, None)?;
        if unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), done) } {
            break;
        }
        let res_v = scope.get(h_res);
        let item = get_prop_result(scope.vm(), res_v, a_val, None)?;
        let h_item = scope.root(item);
        let cb_v = scope.get(h_cb);
        let key_res = scope.vm().call_value(
            cb_v,
            Value::UNDEFINED,
            &[item, Value::from_f64(k_idx as f64)],
        );
        let raw_key = match key_res {
            Ok(k) => k,
            Err(e) => {
                let h_err = scope.root(e);
                let it_v = scope.get(h_iter);
                crate::iter_ops::iterator_close_on_error(scope.vm(), it_v);
                return Err(scope.get(h_err));
            }
        };
        let key = if raw_key.as_f64() == Some(0.0) {
            Value::from_f64(0.0)
        } else {
            raw_key
        };
        let h_key = scope.root(key);
        let m_live = scope.get_ptr(h_map);
        let group_arr = if let Some(existing) = map_get(scope.vm_ref(), m_live, key) {
            existing.as_ptr().unwrap()
        } else {
            let new_arr = alloc_array(scope.vm(), 4, ElementsKind::PackedValues)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            let h_na = scope.root(Value::from_object(new_arr));
            let m_live = scope.get_ptr(h_map);
            let kv = scope.get(h_key);
            let av = scope.get(h_na);
            map_set(scope.vm(), m_live, kv, av, false)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            scope.get_ptr(h_na)
        };
        let item_live = scope.get(h_item);
        array_push(scope.vm(), group_arr, item_live)
            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        k_idx += 1;
    }
    Ok(scope.get(h_map))
}

pub fn builtin_map_method(
    vm: &mut Vm,
    this: Value,
    args: &[Value],
    op: u8,
) -> Result<Value, Value> {
    let Some(ptr) = check_collection_kind(vm, this, CellKind::Map) else {
        return Err(vm.make_type_error("Map method called on non-Map"));
    };
    let k = args.first().copied().unwrap_or(Value::UNDEFINED);
    let v = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    match op {
        0 => Ok(map_get(vm, ptr, k).unwrap_or(Value::UNDEFINED)),
        1 => {
            let saved = vm.push_root(this);
            map_set(vm, ptr, k, v, false).map_err(|_| vm.make_range_error("Out of memory"))?;
            let out = vm.root_at(saved);
            vm.pop_roots(saved);
            Ok(out)
        }
        2 => Ok(Value::from_bool(map_get(vm, ptr, k).is_some())),
        3 => Ok(Value::from_bool(map_delete(vm, ptr, k))),
        4 => {
            collection_clear(vm, ptr);
            Ok(Value::UNDEFINED)
        }
        5 => {
            // forEach(cb, thisArg)
            let cb = k;
            if !crate::proxy::is_callable(vm, cb) {
                return Err(vm.make_type_error("Map.prototype.forEach callback is not a function"));
            }
            let this_arg = v;
            let saved = vm.push_root(this);
            vm.push_root(cb);
            vm.push_root(this_arg);
            let mut idx = 0usize;
            let mut last_epoch =
                unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const CollectionCell)).clear_epoch };
            loop {
                let col = vm.root_at(saved).as_ptr().unwrap();
                let (entries, cur_epoch) = unsafe {
                    let c = &*(vm.heap.ptr_to_raw(col) as *const CollectionCell);
                    (c.entries, c.clear_epoch)
                };
                if cur_epoch != last_epoch {
                    idx = 0;
                    last_epoch = cur_epoch;
                }
                if entries.is_null() {
                    break;
                }
                let raw = vm.heap.ptr_to_raw(entries);
                let len = unsafe { (*(raw as *const SmallValueArrayCell)).len as usize };
                if idx + 2 > len {
                    break;
                }
                let (sk, sv) = unsafe {
                    let s =
                        raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *const SmallValue;
                    (*s.add(idx), *s.add(idx + 1))
                };
                idx += 2;
                if sk != SmallValue::EMPTY {
                    let kv = vm.unpack_small_value(sk);
                    let vv = vm.unpack_small_value(sv);
                    vm.call_value(
                        vm.root_at(saved + 1),
                        vm.root_at(saved + 2),
                        &[vv, kv, vm.root_at(saved)],
                    )?;
                }
            }
            vm.pop_roots(saved);
            Ok(Value::UNDEFINED)
        }
        6 => make_iterator_obj(vm, IterKind::MapKeys, this)
            .map_err(|_| vm.make_range_error("Out of memory")),
        7 => make_iterator_obj(vm, IterKind::MapValues, this)
            .map_err(|_| vm.make_range_error("Out of memory")),
        8 => make_iterator_obj(vm, IterKind::MapEntries, this)
            .map_err(|_| vm.make_range_error("Out of memory")),
        9 => Ok(Value::from_f64(collection_size(vm, ptr) as f64)),
        _ => Ok(Value::UNDEFINED),
    }
}

pub fn builtin_set_method(
    vm: &mut Vm,
    this: Value,
    args: &[Value],
    op: u8,
) -> Result<Value, Value> {
    let Some(ptr) = check_collection_kind(vm, this, CellKind::Set) else {
        return Err(vm.make_type_error("Set method called on non-Set"));
    };
    let k = args.first().copied().unwrap_or(Value::UNDEFINED);
    let this_arg = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    match op {
        0 => {
            let saved = vm.push_root(this);
            set_add(vm, ptr, k, false).map_err(|_| vm.make_range_error("Out of memory"))?;
            let out = vm.root_at(saved);
            vm.pop_roots(saved);
            Ok(out)
        }
        1 => Ok(Value::from_bool(set_has(vm, ptr, k))),
        2 => Ok(Value::from_bool(set_delete(vm, ptr, k))),
        3 => {
            collection_clear(vm, ptr);
            Ok(Value::UNDEFINED)
        }
        4 => {
            // forEach(cb, thisArg)
            if !crate::proxy::is_callable(vm, k) {
                return Err(vm.make_type_error("Set.prototype.forEach callback is not a function"));
            }
            let saved = vm.push_root(this);
            vm.push_root(k);
            vm.push_root(this_arg);
            let mut idx = 0usize;
            let mut last_epoch =
                unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const CollectionCell)).clear_epoch };
            loop {
                let col = vm.root_at(saved).as_ptr().unwrap();
                let (entries, cur_epoch) = unsafe {
                    let c = &*(vm.heap.ptr_to_raw(col) as *const CollectionCell);
                    (c.entries, c.clear_epoch)
                };
                if cur_epoch != last_epoch {
                    idx = 0;
                    last_epoch = cur_epoch;
                }
                if entries.is_null() {
                    break;
                }
                let raw = vm.heap.ptr_to_raw(entries);
                let len = unsafe { (*(raw as *const SmallValueArrayCell)).len as usize };
                if idx >= len {
                    break;
                }
                let sv = unsafe {
                    *(raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *const SmallValue)
                        .add(idx)
                };
                idx += 1;
                if sv != SmallValue::EMPTY {
                    let vv = vm.unpack_small_value(sv);
                    vm.call_value(
                        vm.root_at(saved + 1),
                        vm.root_at(saved + 2),
                        &[vv, vv, vm.root_at(saved)],
                    )?;
                }
            }
            vm.pop_roots(saved);
            Ok(Value::UNDEFINED)
        }
        5 => make_iterator_obj(vm, IterKind::SetValues, this)
            .map_err(|_| vm.make_range_error("Out of memory")),
        6 => make_iterator_obj(vm, IterKind::SetEntries, this)
            .map_err(|_| vm.make_range_error("Out of memory")),
        7 => Ok(Value::from_f64(collection_size(vm, ptr) as f64)),
        _ => Ok(Value::UNDEFINED),
    }
}

pub fn builtin_weakmap_method(
    vm: &mut Vm,
    this: Value,
    args: &[Value],
    op: u8,
) -> Result<Value, Value> {
    let Some(ptr) = check_collection_kind(vm, this, CellKind::WeakMap) else {
        return Err(vm.make_type_error("WeakMap method called on non-WeakMap"));
    };
    let k = args.first().copied().unwrap_or(Value::UNDEFINED);
    let v = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    match op {
        0 => Ok(if can_be_held_weakly(vm, k) {
            map_get(vm, ptr, k).unwrap_or(Value::UNDEFINED)
        } else {
            Value::UNDEFINED
        }),
        1 => {
            if !can_be_held_weakly(vm, k) {
                return Err(vm.make_type_error("Invalid value used as weak map key"));
            }
            let saved = vm.push_root(this);
            map_set(vm, ptr, k, v, true).map_err(|_| vm.make_range_error("Out of memory"))?;
            let out = vm.root_at(saved);
            vm.pop_roots(saved);
            Ok(out)
        }
        2 => Ok(Value::from_bool(
            can_be_held_weakly(vm, k) && map_get(vm, ptr, k).is_some(),
        )),
        3 => Ok(Value::from_bool(
            can_be_held_weakly(vm, k) && map_delete(vm, ptr, k),
        )),
        _ => Ok(Value::UNDEFINED),
    }
}

pub fn builtin_weakset_method(
    vm: &mut Vm,
    this: Value,
    args: &[Value],
    op: u8,
) -> Result<Value, Value> {
    let Some(ptr) = check_collection_kind(vm, this, CellKind::WeakSet) else {
        return Err(vm.make_type_error("WeakSet method called on non-WeakSet"));
    };
    let k = args.first().copied().unwrap_or(Value::UNDEFINED);
    match op {
        0 => {
            if !can_be_held_weakly(vm, k) {
                return Err(vm.make_type_error("Invalid value used in weak set"));
            }
            let saved = vm.push_root(this);
            set_add(vm, ptr, k, true).map_err(|_| vm.make_range_error("Out of memory"))?;
            let out = vm.root_at(saved);
            vm.pop_roots(saved);
            Ok(out)
        }
        1 => Ok(Value::from_bool(
            can_be_held_weakly(vm, k) && set_has(vm, ptr, k),
        )),
        2 => Ok(Value::from_bool(
            can_be_held_weakly(vm, k) && set_delete(vm, ptr, k),
        )),
        _ => Ok(Value::UNDEFINED),
    }
}

pub fn builtin_symbol_ctor(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let desc = match args.first().copied() {
        None => None,
        Some(v) if v.is_undefined() => None,
        Some(v) => Some(vm.format_value(v)),
    };
    let id = vm.symbols.create(desc);
    Ok(Value::from_symbol(id))
}

pub fn builtin_symbol_for(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let key = vm.format_value(args.first().copied().unwrap_or(Value::UNDEFINED));
    Ok(Value::from_symbol(vm.symbols.symbol_for(&key)))
}

pub fn builtin_symbol_key_for(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let v = args.first().copied().unwrap_or(Value::UNDEFINED);
    let Some(sym) = v.as_symbol() else {
        return Err(vm.make_type_error("Symbol.keyFor requires a symbol"));
    };
    match vm.symbols.key_for(sym).map(|s| s.to_string()) {
        Some(k) => {
            let p = vm
                .alloc_str(&k)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            Ok(Value::from_string(p))
        }
        None => Ok(Value::UNDEFINED),
    }
}

pub use crate::proxy::*;
